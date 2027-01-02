use crate::covers::{
    paint_background_texture, paint_cover_with_corners, paint_horizontal_gradient,
    paint_rounded_cover, paint_spinning_vinyl, paint_vertical_gradient, ArtPalette, CoverArt,
    CoverCache,
};
use crate::effects::{
    collect_audio_files_recursive, open_folder_in_explorer, paint_animated_background,
    paint_orbit_visualizer, paint_playlist_hero_backdrop, paint_ring_visualizer,
    paint_strip_visualizer, reveal_file_in_explorer, run_win_open_audio_files,
    run_win_open_folder_dialog, run_win_open_image_dialog, run_win_open_json_dialog,
    run_win_save_csv_dialog, run_win_save_json_dialog,
};
use crate::i18n::{self, LANGUAGES};
use crate::icons::{self, Icon};
use crate::lyric_card::LyricCardInput;
use crate::lyrics::{
    active_line_index, fetch_lyrics, has_synced_timings, has_word_timings, line_progress,
    parse_lrc, strip_lrc_timestamps, word_progress, LyricLine,
};
use crate::models::{EqualizerSettings, RepeatMode, Track};
use crate::native_player::{
    local_utc_offset_secs, NativePlayer, PcLayoutPrefs, PlayHistoryEntry, RecentCollectionEntry,
    RecentSearchItem, UiSnapshot,
};
use crate::playlist_share::{
    decode_share_code, decode_song_share_code, encode_share_code, is_frf_share_link,
    playlist_share_url, share_message, shared_song_to_direct_track, song_share_url,
};
use crate::theme::{
    apply_egui_visuals, apply_font_style, blend, hex_color, install_system_fonts_for_config,
    resolve_palette, with_alpha, ScriptFontNeeds, ThemePalette, THEMES,
};
use crate::ui_modals::ExtraModalsState;
use crate::ui_widgets::{
    accent_circle_btn, collection_list_row, compute_reorder_target, context_menu_row,
    format_duration_words, format_file_size, format_history_timestamp, format_time, icon_btn,
    icon_circle_btn, micro_chip, modal_menu_row, paint_action_icon_at, paint_dnd_floating_badge,
    paint_dnd_insertion_line, paint_drag_grip, paint_eq_bars, paint_small_pill, pill_btn,
    setting_switch_row, settings_tool_card, show_modal_dialog,
    sidebar_nav_btn, sidebar_playlist_btn,
};
use crate::yt_native::{
    ArtistDetailData, CommunityPlaylist, FullSearchResults, HomeShelfRow, SearchPreviewItem,
    TopResultCard,
};
use egui::{
    self, Align, Color32, CornerRadius, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavSection {
    Home,
    Search,
    Library,
    Profile,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LibraryTab {
    Playlists,
    Songs,
    Albums,
    Artists,
    History,
    Discover,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LibrarySort {
    Default,
    TitleAZ,
    ArtistAZ,
    DurationDesc,
    MostPlayed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpandedRightTab {
    Lyrics,
    Queue,
    Related,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CollSort {
    Default,
    TitleAZ,
    ArtistAZ,
    Shortest,
    Longest,
}

impl CollSort {
    fn next(self) -> Self {
        match self {
            Self::Default => Self::TitleAZ,
            Self::TitleAZ => Self::ArtistAZ,
            Self::ArtistAZ => Self::Shortest,
            Self::Shortest => Self::Longest,
            Self::Longest => Self::Default,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::TitleAZ => "Title A–Z",
            Self::ArtistAZ => "Artist A–Z",
            Self::Shortest => "Shortest",
            Self::Longest => "Longest",
        }
    }

    fn apply(self, list: &mut [Track]) {
        match self {
            Self::Default => {}
            Self::TitleAZ => list.sort_by(|a, b| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase())),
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

#[derive(Clone)]
enum ContextMenuTarget {
    Track {
        track: Track,
        list: Vec<Track>,
        idx: usize,
        playlist_id: Option<String>,
    },
    SidebarPlaylist(String),
    QueueItem {
        idx: usize,
        track: Track,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchMode {
    All,
    InLibrary,
    Songs,
    Artists,
    Albums,
    Playlists,
    Videos,
}

#[derive(Clone)]
enum CollectionKind {
    Favorites,
    Downloads,
    Recent,
    Playlist(String),
    Album(String),
    ArtistLocal(String),
    Remote { title: String, subtitle: String, browse_id: String },
    Mix { title: String, subtitle: String, tracks: Vec<Track> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    Language,
    Personalisation,
    Content,
    Playback,
    Downloads,
    Backup,
    Misc,
    Info,
}

#[derive(Clone, Copy)]
pub enum ShellCmd {
    ShowMain,
    ToggleMini,
    Quit,
}

struct EqPreset {
    id: &'static str,
    name: &'static str,
    bands: [f32; 5],
    bass: f32,
    surround: f32,
}

const EQ_PRESETS: &[EqPreset] = &[
    EqPreset { id: "flat", name: "Flat", bands: [0.0, 0.0, 0.0, 0.0, 0.0], bass: 0.0, surround: 0.0 },
    EqPreset { id: "bass-boost", name: "Bass Boost", bands: [8.0, 6.0, 2.0, 0.0, 0.0], bass: 7.0, surround: 0.0 },
    EqPreset { id: "rock", name: "Rock", bands: [5.0, 3.0, -1.0, 3.0, 5.0], bass: 3.0, surround: 2.0 },
    EqPreset { id: "pop", name: "Pop", bands: [-1.0, 2.0, 5.0, 2.0, -2.0], bass: 2.0, surround: 1.0 },
    EqPreset { id: "hip-hop", name: "Hip-Hop", bands: [7.0, 5.0, 0.0, 2.0, 4.0], bass: 6.0, surround: 2.0 },
    EqPreset { id: "electronic", name: "Electronic", bands: [6.0, 4.0, -1.0, 3.0, 6.0], bass: 5.0, surround: 3.0 },
    EqPreset { id: "jazz", name: "Jazz", bands: [3.0, 2.0, 1.0, 2.0, 3.0], bass: 1.0, surround: 2.0 },
    EqPreset { id: "classical", name: "Classical", bands: [4.0, 2.0, -1.0, 2.0, 4.0], bass: 0.0, surround: 4.0 },
    EqPreset { id: "vocal", name: "Vocal", bands: [-3.0, -1.0, 5.0, 6.0, 2.0], bass: 0.0, surround: 1.0 },
    EqPreset { id: "acoustic", name: "Acoustic", bands: [4.0, 2.0, 2.0, 3.0, 4.0], bass: 1.0, surround: 2.0 },
];

const TRENDING_QUERIES: &[&str] = &[
    "Drake",
    "Travis Scott",
    "Future",
    "King Von",
    "Lil Baby",
    "Kendrick Lamar",
    "Metro Boomin",
    "Hip Hop Hits",
];

const DISCOVER_QUERIES: &[&str] = &[
    "top hits popular songs",
    "new music releases",
    "trending hip hop rap",
    "pop hits",
    "chill lofi beats",
    "r&b soul hits",
];

pub static GLOBAL_SHELL_QUEUE: std::sync::OnceLock<Arc<Mutex<VecDeque<ShellCmd>>>> =
    std::sync::OnceLock::new();

pub(crate) struct LyricsState {
    pub(crate) track_id: String,
    pub(crate) duration_rounded: u64,
    pub(crate) loading: bool,
    pub(crate) lines: Vec<LyricLine>,
}

pub struct FrfNativeApp {
    pub(crate) player: Arc<NativePlayer>,
    pub(crate) covers: Arc<CoverCache>,
    shell_rx: Mutex<VecDeque<ShellCmd>>,
    nav: NavSection,
    sidebar_open: bool,
    sidebar_width: f32,
    show_right_panel: bool,
    player_width: f32,
    pub(crate) expanded_player: bool,
    expanded_drag_y: f32,
    pub(crate) show_mini: bool,
    mini_close_requested: Arc<AtomicBool>,

    // Home discovery
    pub(crate) home_picks: Arc<Mutex<Vec<Track>>>,
    home_feed: Arc<Mutex<Vec<HomeShelfRow>>>,
    home_feed_loading_more: Arc<Mutex<bool>>,
    home_feed_exhausted: Arc<Mutex<bool>>,
    mix_extras: Arc<Mutex<HashMap<String, Vec<Track>>>>,
    mix_extras_seeded_key: String,
    more_like: Arc<Mutex<Option<(String, String, Vec<Track>)>>>,
    more_like_seed: Option<String>,
    quick_picks_page: usize,
    saved_mix_names: HashSet<String>,
    home_strip_scroll: HashMap<String, f32>,
    home_artist_photos: Arc<Mutex<HashMap<String, (Option<String>, Option<String>)>>>,
    home_artist_photos_requested: HashSet<String>,
    pending_speed_slider: Option<f32>,

    // Search
    search_input: String,
    submitted_query: String,
    pub(crate) focus_search_next: bool,
    search_mode: SearchMode,
    search_results: Arc<Mutex<FullSearchResults>>,
    searching: Arc<Mutex<bool>>,
    search_gen: Arc<AtomicU64>,
    search_loading_more: Arc<Mutex<bool>>,
    search_artists_loading_more: Arc<Mutex<bool>>,
    search_albums_loading_more: Arc<Mutex<bool>>,
    search_playlists_loading_more: Arc<Mutex<bool>>,
    suggestions: Arc<Mutex<(String, Vec<String>)>>,
    suggestion_previews: Arc<Mutex<(String, Vec<SearchPreviewItem>)>>,
    suggest_gen: Arc<AtomicU64>,
    suggest_selected_idx: Option<usize>,
    suggestions_open: bool,
    last_suggest_at: Option<f64>,
    suggest_query_sent: String,
    search_history: Vec<String>,
    recent_search_items: Vec<RecentSearchItem>,

    // Artist & Collection views
    active_artist: Option<String>,
    artist_cache: Arc<Mutex<HashMap<String, ArtistDetailData>>>,
    artist_loading: Arc<Mutex<bool>>,
    artist_gen: Arc<AtomicU64>,
    collection: Option<CollectionKind>,
    remote_tracks: Arc<Mutex<HashMap<String, Vec<Track>>>>,
    remote_loading: Arc<Mutex<bool>>,
    coll_filter: String,
    coll_search_open: bool,
    coll_sort: CollSort,
    coll_select_mode: bool,
    coll_selected_ids: HashSet<String>,
    coll_batch_pl_picker: bool,
    queue_filter_open: bool,
    queue_filter: String,
    queue_drag_idx: Option<usize>,
    playlist_drag: Option<(String, usize)>,
    show_remaining_time: bool,
    pub(crate) renaming_playlist_id: Option<String>,
    pub(crate) rename_buf: String,

    // Library & Modals
    lib_tab: LibraryTab,
    library_sort: LibrarySort,
    lib_filter: String,
    discover_tracks: Arc<Mutex<Vec<Track>>>,
    discover_loading: Arc<Mutex<bool>>,
    discover_query_idx: usize,
    expanded_right_tab: ExpandedRightTab,
    expanded_show_sleep: bool,
    square_cover_art: bool,
    saving_queue_open: bool,
    saving_queue_name: String,
    pub(crate) eq_modal_open: bool,
    pub(crate) stats_modal_open: bool,
    pub(crate) health_modal_open: bool,
    pub(crate) shortcuts_modal_open: bool,
    eq_custom_name: String,
    eq_import_paste_open: bool,
    eq_import_paste_buf: String,
    pending_async_toast: Arc<Mutex<Option<String>>>,
    cached_audio_devices: (f64, String, Vec<String>),
    cached_ram_mb: (f64, Option<(f32, f32)>),
    new_playlist_name: String,
    creating_playlist: bool,
    pub(crate) import_playlist_open: bool,
    pub(crate) import_url_input: String,
    pub(crate) import_status: Arc<Mutex<Option<String>>>,
    playlist_picker_track: Option<Track>,
    picker_show_create: bool,
    picker_new_name: String,
    options_track: Option<(Track, Option<String>)>,
    options_show_sleep: bool,
    options_show_info: bool,
    context_menu: Option<(Pos2, u64, ContextMenuTarget)>,

    // Lyrics
    pub(crate) show_lyrics: bool,
    pub(crate) lyrics_follow: bool,
    pub(crate) lyrics_panel_scale: f32,
    pub(crate) lyrics_state: Arc<Mutex<LyricsState>>,
    pub(crate) lyrics_offsets: HashMap<String, f32>,
    pub(crate) lyrics_copied_until: f64,
    pub(crate) lyrics_last_scrolled: (String, Option<usize>),
    pub(crate) lyrics_follow_paused_until: f64,

    // Settings
    settings_section: Option<SettingsSection>,
    backup_status: Arc<Mutex<Option<String>>>,
    last_font_style: String,
    last_lang: String,
    loaded_script_fonts: ScriptFontNeeds,

    // Extra Modals (Alarm, Device Sync, Lyric Card, Licenses, Suggestions, Playlist Menu)
    pub(crate) extra: ExtraModalsState,

    // Extra parity UI state
    heart_pop_until: f64,
    artist_show_all_popular: bool,
    artist_show_all_albums: bool,
    artist_bio_expanded: bool,
    artist_extra_songs: Arc<Mutex<HashMap<String, (Vec<Track>, Option<String>, bool)>>>,
    artist_loading_more: Arc<Mutex<bool>>,
    pl_add_query: String,
    pl_add_results: Arc<Mutex<Vec<Track>>>,
    pl_add_searching: Arc<Mutex<bool>>,
    pl_add_gen: Arc<AtomicU64>,
    pl_add_searched_empty: Arc<Mutex<bool>>,
    pl_add_selected_ids: HashSet<String>,
    pub(crate) pending_local_files: Arc<Mutex<Option<Vec<std::path::PathBuf>>>>,
    pending_share_links: Arc<Mutex<Vec<String>>>,
    yt_api_key_buf: String,

    // Runtime animation / scrubbing / speculative hover prefetch
    vinyl_angle: f32,
    last_frame_time: f64,
    last_view_hash: u64,
    view_changed_at: f64,
    last_cover_track_id: String,
    cover_pop_at: f64,
    scrubbing_time: Option<f64>,
    hover_prefetch: Option<(String, f64)>,
    last_hover_prefetch_at: f64,
    last_window_title: String,
    logo_tex: Option<egui::TextureHandle>,
}

fn extract_history_youtube_id(song_id: &str) -> Option<String> {
    if song_id.starts_with("local-") || song_id.starts_with("local_") {
        return None;
    }
    let stripped = song_id
        .strip_prefix("yt-")
        .or_else(|| song_id.strip_prefix("yt_"))
        .unwrap_or(song_id);
    if stripped.len() == 11
        && stripped
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Some(stripped.to_string())
    } else {
        None
    }
}

fn build_logo_mask_image(png_bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(png_bytes).ok()?;
    let mut rgba = img.into_rgba8();
    let w = rgba.width() as usize;
    let h = rgba.height() as usize;
    for px in rgba.pixels_mut() {
        let orig_a = px[3] as f32 / 255.0;
        let lum = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32) / 255.0;
        let note_a = ((lum - 0.35) / 0.55).clamp(0.0, 1.0);
        px[0] = 255;
        px[1] = 255;
        px[2] = 255;
        px[3] = (note_a * orig_a * 255.0).round() as u8;
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw()))
}

fn paint_themed_logo(ui: &Ui, rect: Rect, tex: &egui::TextureHandle, pal: &ThemePalette) {
    let r = (rect.width().min(rect.height()) * 0.24).round().clamp(4.0, 12.0) as u8;
    ui.painter().rect_filled(rect, CornerRadius::same(r), pal.highlight);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(r),
        Stroke::new(1.0_f32, with_alpha(pal.border, 90)),
        egui::StrokeKind::Inside,
    );
    let pad = (rect.width().min(rect.height()) * 0.04).round();
    let inner = rect.shrink(pad);
    ui.painter().image(
        tex.id(),
        inner,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        pal.text_inverse,
    );
}

impl FrfNativeApp {
    pub fn new(
        egui_ctx: &egui::Context,
        player: Arc<NativePlayer>,
        covers: Arc<CoverCache>,
        shell_queue: Arc<Mutex<VecDeque<ShellCmd>>>,
        home_picks: Arc<Mutex<Vec<Track>>>,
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
            egui_ctx,
            init_lang,
            &init_snap.settings.font_style,
            init_scripts,
        );
        apply_font_style(egui_ctx, &init_snap.settings.font_style);
        // Trim initial Windows working-set spike once startup layout & first covers settle,
        // then periodically compact heap & release stale off-screen textures every 45s.
        {
            let p_mem = player.clone();
            let c_mem = covers.clone();
            player.runtime.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                crate::win_integration::trim_process_working_set();
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(45));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                tick.tick().await;
                loop {
                    tick.tick().await;
                    let snap = p_mem.cached_snapshot();
                    let cur = snap.current_track.as_ref().and_then(|t| t.cover_url.clone());
                    let bg = snap.settings.background_image.clone();
                    let av = snap.settings.profile_avatar.clone();
                    let mut keep: Vec<&str> = Vec::with_capacity(3);
                    if let Some(ref u) = cur {
                        keep.push(u.as_str());
                    }
                    if let Some(ref u) = bg {
                        keep.push(u.as_str());
                    }
                    if let Some(ref u) = av {
                        keep.push(u.as_str());
                    }
                    c_mem.trim_for_active(&keep);
                    crate::win_integration::trim_process_working_set();
                }
            });
        }
        let persisted_search_history = player.search_history();
        let persisted_recent_items = player.recent_search_items();
        let pc_layout = player.pc_layout();
        let lyrics_fs_layout = player.lyrics_fs_layout();
        let welcome_needed = player.welcome_needed();
        let yt_api_key_buf = player.youtube_data_api_key();
        player.bind_egui(egui_ctx.clone());

        {
            let mut hp = home_picks.lock().unwrap();
            if hp.is_empty() {
                let cached = player.cached_home_picks();
                if !cached.is_empty() {
                    *hp = cached;
                }
            }
        }

        let mut style = (*egui_ctx.global_style()).clone();
        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        egui_ctx.set_global_style(style);

        let start_offline = player.offline_only();
        if !start_offline {
            let p_home = player.clone();
            let hp_arc = home_picks.clone();
            let ctx_home = egui_ctx.clone();
            // Artists chosen on the welcome page come before YouTube's generic picks.
            let favourites: Vec<String> = init_snap
                .settings
                .extra
                .get("favoriteArtists")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            player.runtime.spawn(async move {
                let mut picks = picks_for_artists(&p_home.youtube, &favourites).await;
                if picks.is_empty() {
                    picks = p_home.youtube.home_quick_picks().await;
                }
                if !picks.is_empty() {
                    p_home.save_cached_home_picks(&picks);
                    // Pre-warm the top 2 Quick Picks in background so first Home click plays instantly
                    for (i, t) in picks.iter().take(2).enumerate() {
                        if let Some(ref yt) = t.youtube_id {
                            p_home.prefetch_track(yt.clone(), 400 + (i as u64) * 500);
                        }
                    }
                    *hp_arc.lock().unwrap() = picks;
                    ctx_home.request_repaint();
                }
            });
        }

        let cached_feed = player.cached_home_feed();
        let home_feed = Arc::new(Mutex::new(cached_feed));
        if !start_offline {
            let p_feed = player.clone();
            let hf_arc = home_feed.clone();
            let ctx_feed = egui_ctx.clone();
            player.runtime.spawn(async move {
                let rows = p_feed.youtube.fetch_home_feed_rows().await;
                if !rows.is_empty() {
                    p_feed.save_cached_home_feed(&rows);
                    *hf_arc.lock().unwrap() = rows;
                    ctx_feed.request_repaint();
                }
            });
        }

        let cached_mix_extras = player.cached_mix_extras();
        let _ = shell_queue;
        Self {
            player,
            covers,
            shell_rx: Mutex::new(VecDeque::new()),
            nav: match init_snap.settings.startup_tab.as_str() {
                "search" => NavSection::Search,
                "library" => NavSection::Library,
                _ => NavSection::Home,
            },
            sidebar_open: pc_layout.sidebar_open,
            sidebar_width: pc_layout.sidebar_width,
            show_right_panel: pc_layout.player_open,
            player_width: pc_layout.player_width,
            expanded_player: false,
            expanded_drag_y: 0.0,
            show_mini: false,
            mini_close_requested: Arc::new(AtomicBool::new(false)),
            home_picks,
            home_feed,
            home_feed_loading_more: Arc::new(Mutex::new(false)),
            home_feed_exhausted: Arc::new(Mutex::new(false)),
            mix_extras: Arc::new(Mutex::new(cached_mix_extras)),
            mix_extras_seeded_key: String::new(),
            more_like: Arc::new(Mutex::new(None)),
            more_like_seed: None,
            quick_picks_page: 0,
            saved_mix_names: HashSet::new(),
            home_strip_scroll: HashMap::new(),
            home_artist_photos: Arc::new(Mutex::new(HashMap::new())),
            home_artist_photos_requested: HashSet::new(),
            pending_speed_slider: None,
            search_input: String::new(),
            submitted_query: String::new(),
            focus_search_next: false,
            search_mode: SearchMode::All,
            search_results: Arc::new(Mutex::new(FullSearchResults::default())),
            searching: Arc::new(Mutex::new(false)),
            search_gen: Arc::new(AtomicU64::new(0)),
            search_loading_more: Arc::new(Mutex::new(false)),
            search_artists_loading_more: Arc::new(Mutex::new(false)),
            search_albums_loading_more: Arc::new(Mutex::new(false)),
            search_playlists_loading_more: Arc::new(Mutex::new(false)),
            suggestions: Arc::new(Mutex::new((String::new(), Vec::new()))),
            suggestion_previews: Arc::new(Mutex::new((String::new(), Vec::new()))),
            suggest_gen: Arc::new(AtomicU64::new(0)),
            suggest_selected_idx: None,
            suggestions_open: false,
            last_suggest_at: None,
            suggest_query_sent: String::new(),
            search_history: persisted_search_history,
            recent_search_items: persisted_recent_items,
            active_artist: None,
            artist_cache: Arc::new(Mutex::new(HashMap::new())),
            artist_loading: Arc::new(Mutex::new(false)),
            artist_gen: Arc::new(AtomicU64::new(0)),
            collection: None,
            remote_tracks: Arc::new(Mutex::new(HashMap::new())),
            remote_loading: Arc::new(Mutex::new(false)),
            coll_filter: String::new(),
            coll_search_open: false,
            coll_sort: CollSort::Default,
            coll_select_mode: false,
            coll_selected_ids: HashSet::new(),
            coll_batch_pl_picker: false,
            queue_filter_open: false,
            queue_filter: String::new(),
            queue_drag_idx: None,
            playlist_drag: None,
            show_remaining_time: false,
            renaming_playlist_id: None,
            rename_buf: String::new(),
            lib_tab: LibraryTab::Playlists,
            library_sort: LibrarySort::Default,
            lib_filter: String::new(),
            discover_tracks: Arc::new(Mutex::new(Vec::new())),
            discover_loading: Arc::new(Mutex::new(false)),
            discover_query_idx: 0,
            expanded_right_tab: ExpandedRightTab::Lyrics,
            expanded_show_sleep: false,
            square_cover_art: init_snap.settings.now_playing_art_style == "rounded",
            saving_queue_open: false,
            saving_queue_name: String::new(),
            eq_modal_open: false,
            stats_modal_open: false,
            health_modal_open: false,
            shortcuts_modal_open: false,
            eq_custom_name: String::new(),
            eq_import_paste_open: false,
            eq_import_paste_buf: String::new(),
            pending_async_toast: Arc::new(Mutex::new(None)),
            cached_audio_devices: (-10.0, String::new(), Vec::new()),
            cached_ram_mb: (-10.0, None),
            new_playlist_name: String::new(),
            creating_playlist: false,
            import_playlist_open: false,
            import_url_input: String::new(),
            import_status: Arc::new(Mutex::new(None)),
            playlist_picker_track: None,
            picker_show_create: false,
            picker_new_name: String::new(),
            options_track: None,
            options_show_sleep: false,
            options_show_info: false,
            context_menu: None,
            show_lyrics: false,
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
            settings_section: None,
            backup_status: Arc::new(Mutex::new(None)),
            last_font_style: init_snap.settings.font_style.clone(),
            last_lang: init_snap.settings.language.clone(),
            loaded_script_fonts: init_scripts,
            extra: {
                let mut e = ExtraModalsState::default();
                e.welcome_open = welcome_needed;
                e.lyrics_fs_layout = lyrics_fs_layout;
                e
            },
            heart_pop_until: 0.0,
            artist_show_all_popular: false,
            artist_show_all_albums: false,
            artist_bio_expanded: false,
            artist_extra_songs: Arc::new(Mutex::new(HashMap::new())),
            artist_loading_more: Arc::new(Mutex::new(false)),
            pl_add_query: String::new(),
            pl_add_results: Arc::new(Mutex::new(Vec::new())),
            pl_add_searching: Arc::new(Mutex::new(false)),
            pl_add_gen: Arc::new(AtomicU64::new(0)),
            pl_add_searched_empty: Arc::new(Mutex::new(false)),
            pl_add_selected_ids: HashSet::new(),
            pending_local_files: Arc::new(Mutex::new(None)),
            pending_share_links: Arc::new(Mutex::new(Vec::new())),
            yt_api_key_buf,
            vinyl_angle: 0.0,
            last_frame_time: 0.0,
            last_view_hash: 0,
            view_changed_at: -10.0,
            last_cover_track_id: String::new(),
            cover_pop_at: -10.0,
            scrubbing_time: None,
            hover_prefetch: None,
            last_hover_prefetch_at: 0.0,
            last_window_title: String::from("FRF Music"),
            logo_tex: build_logo_mask_image(crate::APP_ICON_PNG).map(|color_img| {
                egui_ctx.load_texture("frf_app_logo", color_img, egui::TextureOptions::LINEAR)
            }),
        }
    }

    pub fn queue_startup_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        if !paths.is_empty() {
            let mut slot = self.pending_local_files.lock().unwrap();
            match &mut *slot {
                Some(existing) => existing.extend(paths),
                None => *slot = Some(paths),
            }
        }
    }

    pub fn queue_startup_links(&mut self, links: Vec<String>) {
        if !links.is_empty() {
            self.pending_share_links.lock().unwrap().extend(links);
        }
    }

    fn handle_incoming_share_link(&mut self, raw: &str, ctx: &egui::Context) {
        let now_s = ctx.input(|i| i.time);
        if let Some(pl) = decode_share_code(raw) {
            self.import_playlist_open = true;
            self.import_url_input = raw.to_string();
            self.extra.import_name = pl.name.clone();
            self.extra.import_kind = "share".into();
            self.extra.import_parsed = Some(pl);
            self.extra.import_notice.clear();
            *self.import_status.lock().unwrap() = None;
            self.show_toast("Loaded shared playlist — click Import to save!", now_s);
            return;
        }
        if let Some(song) = decode_song_share_code(raw) {
            if let Some(track) = shared_song_to_direct_track(&song) {
                self.record_recent_track(&track);
                self.player.play_with_radio(track.clone(), vec![track]);
                self.show_toast(format!("Playing shared song: {}", song.t), now_s);
            } else {
                let q = if song.a.is_empty() {
                    song.t.clone()
                } else {
                    format!("{} {}", song.t, song.a)
                };
                self.search_mode = SearchMode::All;
                self.trigger_search(&q, ctx);
                self.show_toast(format!("Searching shared song: {}", song.t), now_s);
            }
        }
    }

    pub(crate) fn go_nav_section(&mut self, sec: NavSection) {
        self.nav = sec;
        self.collection = None;
        self.active_artist = None;
        self.settings_section = None;
        self.expanded_player = false;
    }

    fn navigate_back(&mut self) -> bool {
        if self.expanded_player {
            self.expanded_player = false;
            return true;
        }
        if self.active_artist.is_some() {
            self.active_artist = None;
            return true;
        }
        if self.collection.is_some() {
            self.collection = None;
            return true;
        }
        if self.nav == NavSection::Settings && self.settings_section.is_some() {
            self.settings_section = None;
            return true;
        }
        false
    }

    /// Speculatively warms the stream URL + 64 KiB initial chunk when the pointer rests
    /// on a track for >=160ms, so clicking starts audio near-instantly.
    fn note_hovered_track(&mut self, ctx: &egui::Context, snap: &UiSnapshot, track: &Track, now_s: f64) {
        if self.player.offline_only() {
            return;
        }
        let Some(ref yt_id) = track.youtube_id else {
            return;
        };
        if snap.current_track.as_ref().map(|c| c.id.as_str()) == Some(track.id.as_str()) {
            return;
        }
        if snap.downloads.iter().any(|id| id == &track.id) {
            return;
        }
        if self.player.youtube.is_cached_or_inflight(yt_id) {
            return;
        }
        match &self.hover_prefetch {
            Some((prev_id, started_at)) if prev_id == yt_id => {
                let elapsed = now_s - *started_at;
                if elapsed >= 0.16 && now_s - self.last_hover_prefetch_at >= 0.45 {
                    self.last_hover_prefetch_at = now_s;
                    self.player.prefetch_track(yt_id.clone(), 0);
                } else if elapsed < 0.20 {
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
                }
            }
            _ => {
                self.hover_prefetch = Some((yt_id.clone(), now_s));
                ctx.request_repaint_after(std::time::Duration::from_millis(170));
            }
        }
    }

    fn open_context_menu(&mut self, ctx: &egui::Context, fallback: Pos2, target: ContextMenuTarget) {
        let pos = ctx.pointer_interact_pos().unwrap_or(fallback);
        let frame = ctx.cumulative_frame_nr();
        self.context_menu = Some((pos, frame, target));
    }

    pub fn open_playlist_collection(&mut self, pid: &str) {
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
        self.collection = Some(CollectionKind::Playlist(pid.to_string()));
        self.active_artist = None;
        self.nav = NavSection::Library;
        self.coll_filter.clear();
        self.coll_search_open = false;
        self.pl_add_query.clear();
        self.pl_add_gen.fetch_add(1, Ordering::Relaxed);
        self.pl_add_results.lock().unwrap().clear();
        *self.pl_add_searching.lock().unwrap() = false;
        *self.pl_add_searched_empty.lock().unwrap() = false;
        self.pl_add_selected_ids.clear();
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
        self.collection = Some(CollectionKind::Album(album.to_string()));
        self.active_artist = None;
        self.coll_filter.clear();
        self.coll_search_open = false;
    }

    pub(crate) fn open_history_tab(&mut self) {
        self.nav = NavSection::Library;
        self.lib_tab = LibraryTab::History;
        self.collection = None;
        self.active_artist = None;
        self.settings_section = None;
        self.expanded_player = false;
    }

    fn open_recent_collection(&mut self, entry: &RecentCollectionEntry, snap: &UiSnapshot, ctx: &egui::Context) {
        match entry.kind.as_str() {
            "playlist" => {
                if snap.playlists.iter().any(|p| p.id == entry.id) {
                    self.open_playlist_collection(&entry.id);
                }
            }
            "album" => {
                self.open_album_collection(&entry.id, snap);
            }
            "favorites" => {
                self.collection = Some(CollectionKind::Favorites);
                self.active_artist = None;
            }
            "downloads" => {
                self.collection = Some(CollectionKind::Downloads);
                self.active_artist = None;
            }
            "remote" => {
                self.open_remote_collection_with_thumb(
                    entry.title.clone(),
                    entry.subtitle.clone(),
                    entry.id.clone(),
                    entry.thumbnail.clone(),
                    ctx,
                );
            }
            _ => {
                if snap.playlists.iter().any(|p| p.id == entry.id) {
                    self.open_playlist_collection(&entry.id);
                } else {
                    self.open_album_collection(&entry.id, snap);
                }
            }
        }
    }

    pub fn close_if_deleted_playlist(&mut self, pid: &str) {
        if matches!(&self.collection, Some(CollectionKind::Playlist(c)) if c == pid) {
            self.collection = None;
        }
    }

    pub fn clear_collection(&mut self) {
        self.collection = None;
    }

    pub fn select_tab_str(&mut self, tab: &str) {
        self.collection = None;
        self.active_artist = None;
        self.settings_section = None;
        self.nav = match tab.to_ascii_lowercase().as_str() {
            "search" => NavSection::Search,
            "library" => NavSection::Library,
            "settings" => NavSection::Settings,
            "profile" => NavSection::Profile,
            _ => NavSection::Home,
        };
    }

    fn persist_pc_layout(&self) {
        self.player.save_pc_layout(PcLayoutPrefs {
            sidebar_width: self.sidebar_width.clamp(180.0, 380.0),
            sidebar_open: self.sidebar_open,
            player_width: self.player_width.clamp(260.0, 560.0),
            player_open: self.show_right_panel,
        });
    }

    fn record_recent_track(&mut self, track: &Track) {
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

    fn record_recent_artist(&mut self, name: &str, thumb: Option<String>) {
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

    pub fn trigger_search(&mut self, query: &str, ctx: &egui::Context) {
        let clean = query.trim().to_string();
        if clean.is_empty() {
            return;
        }
        // Handle pasted share links, Spotify URLs, and YouTube video/playlist URLs immediately.
        if let Some(action) = detect_search_url(&clean) {
            self.suggestions_open = false;
            self.suggest_selected_idx = None;
            let now_s = ctx.input(|i| i.time);
            match action {
                SearchUrlAction::ShareLink(raw) => {
                    self.handle_incoming_share_link(&raw, ctx);
                    return;
                }
                SearchUrlAction::SpotifyPlaylist(url) => {
                    self.import_playlist_open = true;
                    self.import_url_input = url;
                    self.extra.import_kind = "spotify".into();
                    self.extra.import_notice.clear();
                    *self.import_status.lock().unwrap() = None;
                    self.show_toast("Spotify playlist detected — click Import to load!", now_s);
                    return;
                }
                SearchUrlAction::SpotifyTrack(url) => {
                    let p = self.player.clone();
                    let egui_ctx = ctx.clone();
                    let out = self.search_results.clone();
                    let flag = self.searching.clone();
                    let gen_ref = self.search_gen.clone();
                    let my_gen = self.search_gen.fetch_add(1, Ordering::Relaxed) + 1;
                    self.nav = NavSection::Search;
                    self.search_input = clean.clone();
                    self.submitted_query = "Spotify link".to_string();
                    *flag.lock().unwrap() = true;
                    self.show_toast("Looking up Spotify track...", now_s);
                    self.player.runtime.spawn(async move {
                        let oembed_url = format!(
                            "https://open.spotify.com/oembed?url={}",
                            url.replace('&', "%26")
                        );
                        let title = if let Ok(Ok(resp)) = tokio::time::timeout(
                            std::time::Duration::from_secs(3),
                            p.http.get(&oembed_url).send(),
                        )
                        .await
                        {
                            resp.json::<serde_json::Value>()
                                .await
                                .ok()
                                .and_then(|v| v.get("title").and_then(|t| t.as_str()).map(|s| s.to_string()))
                        } else {
                            None
                        };
                        if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
                            let res = p.youtube.search_all(&t).await;
                            if gen_ref.load(Ordering::Relaxed) == my_gen {
                                *out.lock().unwrap() = res;
                                *flag.lock().unwrap() = false;
                            }
                        } else if gen_ref.load(Ordering::Relaxed) == my_gen {
                            *flag.lock().unwrap() = false;
                        }
                        egui_ctx.request_repaint();
                    });
                    return;
                }
                SearchUrlAction::YouTubePlaylist(pl_id) => {
                    let browse_id = if pl_id.starts_with("VL") || pl_id.starts_with("MP") {
                        pl_id
                    } else {
                        format!("VL{pl_id}")
                    };
                    self.open_remote_collection_with_thumb(
                        "YouTube Playlist".to_string(),
                        "Pasted link".to_string(),
                        browse_id,
                        None,
                        ctx,
                    );
                    self.show_toast("Opening YouTube playlist...", now_s);
                    return;
                }
                SearchUrlAction::YouTubeVideo(vid) => {
                    let p = self.player.clone();
                    let egui_ctx = ctx.clone();
                    self.show_toast("Loading YouTube link...", now_s);
                    self.player.runtime.spawn(async move {
                        let oembed_url = format!(
                            "https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={vid}&format=json"
                        );
                        let (mut title, mut artist, mut thumb) = (
                            "YouTube Track".to_string(),
                            "YouTube".to_string(),
                            Some(format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg")),
                        );
                        if let Ok(Ok(resp)) = tokio::time::timeout(
                            std::time::Duration::from_secs(3),
                            p.http.get(&oembed_url).send(),
                        )
                        .await
                        {
                            if let Ok(v) = resp.json::<serde_json::Value>().await {
                                if let Some(t) = v.get("title").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                                    title = t.to_string();
                                }
                                if let Some(a) = v.get("author_name").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                                    artist = a.to_string();
                                }
                                if let Some(u) = v.get("thumbnail_url").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                                    thumb = Some(u.to_string());
                                }
                            }
                        }
                        let track = Track {
                            id: format!("yt-{vid}"),
                            title,
                            artist,
                            album: "Unknown Album".to_string(),
                            duration: 0.0,
                            url: String::new(),
                            cover_url: thumb,
                            is_local: Some(false),
                            is_you_tube: Some(true),
                            youtube_id: Some(vid),
                            genre: None,
                            added_at: 0,
                        };
                        p.play_with_radio(track.clone(), vec![track]);
                        egui_ctx.request_repaint();
                    });
                    return;
                }
            }
        }
        self.nav = NavSection::Search;
        self.expanded_player = false;
        self.collection = None;
        self.active_artist = None;
        self.suggestions_open = false;
        self.suggest_selected_idx = None;
        self.search_input = clean.clone();
        self.submitted_query = clean.clone();
        self.search_history.retain(|q| !q.eq_ignore_ascii_case(&clean));
        self.search_history.insert(0, clean.clone());
        if self.search_history.len() > 12 {
            self.search_history.truncate(12);
        }
        self.player.push_search_history(&clean);

        *self.search_loading_more.lock().unwrap() = false;
        *self.search_artists_loading_more.lock().unwrap() = false;
        *self.search_albums_loading_more.lock().unwrap() = false;
        *self.search_playlists_loading_more.lock().unwrap() = false;
        let my_gen = self.search_gen.fetch_add(1, Ordering::Relaxed) + 1;
        if self.player.offline_only() {
            *self.searching.lock().unwrap() = false;
            *self.search_results.lock().unwrap() = FullSearchResults::default();
            self.search_mode = SearchMode::InLibrary;
            return;
        }
        // Reset stuck offline-only library filter when running an online search.
        if self.search_mode == SearchMode::InLibrary {
            self.search_mode = SearchMode::All;
        }
        *self.searching.lock().unwrap() = true;
        let p = self.player.clone();
        let out = self.search_results.clone();
        let flag = self.searching.clone();
        let gen_ref = self.search_gen.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let res = p.youtube.search_all(&clean).await;
            if gen_ref.load(Ordering::Relaxed) == my_gen {
                *out.lock().unwrap() = res;
                *flag.lock().unwrap() = false;
            }
            egui_ctx.request_repaint();
        });
    }

    /// Plays the YouTube video in its own small Edge window: hardware decoded, and
    /// nothing is left running in this app. The app's audio pauses so they don't overlap.
    fn watch_video(&mut self, ctx: &egui::Context, track: &Track) {
        let Some(id) = track.youtube_id.as_deref() else {
            return;
        };
        let snap = self.player.cached_snapshot();
        let mut url = format!("https://www.youtube.com/watch?v={id}");
        if snap.current_track.as_ref().is_some_and(|c| c.id == track.id) {
            // Carry on from where the song is.
            let (at, _) = self.player.live_timing(snap.duration);
            if at >= 5.0 {
                url.push_str(&format!("&t={}s", at as u64));
            }
        }
        if snap.is_playing {
            self.player.toggle_play();
        }
        let opened = ["ProgramFiles(x86)", "ProgramFiles"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|root| std::path::PathBuf::from(root).join(r"Microsoft\Edge\Application\msedge.exe"))
            .find(|exe| exe.exists())
            .is_some_and(|exe| {
                std::process::Command::new(exe)
                    .arg(format!("--app={url}"))
                    .arg("--window-size=960,600")
                    .spawn()
                    .is_ok()
            });
        if !opened {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
    }

    pub(crate) fn open_artist(&mut self, name: &str, ctx: &egui::Context) {
        self.open_artist_with_id(name, None, ctx);
    }

    fn open_artist_with_id(&mut self, name: &str, browse_id: Option<String>, ctx: &egui::Context) {
        let clean = name.trim().to_string();
        if clean.is_empty() {
            return;
        }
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
            let my_gen = self.artist_gen.fetch_add(1, Ordering::Relaxed) + 1;
            *self.artist_loading.lock().unwrap() = true;
            let p = self.player.clone();
            let cache = self.artist_cache.clone();
            let flag = self.artist_loading.clone();
            let gen_ref = self.artist_gen.clone();
            let egui_ctx = ctx.clone();
            self.player.runtime.spawn(async move {
                let detail = p
                    .youtube
                    .fetch_artist_detail_with_id(&clean, browse_id.as_deref())
                    .await;
                {
                    let mut g = cache.lock().unwrap();
                    if g.len() >= 6 && !g.contains_key(&clean) {
                        if let Some(evict) = g.keys().next().cloned() {
                            g.remove(&evict);
                        }
                    }
                    g.insert(clean, detail);
                }
                if gen_ref.load(Ordering::Relaxed) == my_gen {
                    *flag.lock().unwrap() = false;
                }
                egui_ctx.request_repaint();
            });
        } else {
            self.artist_gen.fetch_add(1, Ordering::Relaxed);
            *self.artist_loading.lock().unwrap() = false;
        }
    }

    fn open_remote_collection(&mut self, title: String, subtitle: String, browse_id: String, ctx: &egui::Context) {
        self.open_remote_collection_with_thumb(title, subtitle, browse_id, None, ctx);
    }

    fn open_remote_collection_with_thumb(
        &mut self,
        title: String,
        subtitle: String,
        browse_id: String,
        thumbnail: Option<String>,
        ctx: &egui::Context,
    ) {
        self.player
            .record_recent_collection(&browse_id, &title, &subtitle, "remote", thumbnail);
        self.collection = Some(CollectionKind::Remote {
            title,
            subtitle,
            browse_id: browse_id.clone(),
        });
        self.active_artist = None;
        self.coll_filter.clear();
        let has = self.remote_tracks.lock().unwrap().contains_key(&browse_id);
        if !has && !self.player.offline_only() {
            *self.remote_loading.lock().unwrap() = true;
            let p = self.player.clone();
            let cache = self.remote_tracks.clone();
            let flag = self.remote_loading.clone();
            let egui_ctx = ctx.clone();
            self.player.runtime.spawn(async move {
                let tracks = p.youtube.fetch_playlist_tracks(&browse_id).await;
                {
                    let mut g = cache.lock().unwrap();
                    if g.len() >= 6 && !g.contains_key(&browse_id) {
                        if let Some(evict) = g.keys().next().cloned() {
                            g.remove(&evict);
                        }
                    }
                    g.insert(browse_id, tracks);
                }
                *flag.lock().unwrap() = false;
                egui_ctx.request_repaint();
            });
        }
    }

    fn ensure_lyrics_loaded(&self, track: &Track, live_dur_sec: f64, ctx: &egui::Context) {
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
                if let Some(cached) = crate::lyrics::load_offline_lyrics(&data_dir, &track.title, &track.artist) {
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
                    crate::lyrics::save_offline_lyrics(&data_dir, &title, &artist, txt);
                }
            }
            let mut g = state.lock().unwrap();
            if g.track_id == tid && g.duration_rounded == song_len {
                if let Some(txt) = raw {
                    g.lines = parse_lrc(&txt);
                } else if !same_track && g.lines.is_empty() {
                    if let Some(cached) = crate::lyrics::load_offline_lyrics(&data_dir, &title, &artist) {
                        g.lines = parse_lrc(&cached);
                    }
                }
                g.loading = false;
            }
            egui_ctx.request_repaint();
        });
    }

    pub fn on_exit(&self) {
        self.player.persist_session();
    }

    pub fn trim_memory_for_background(&self) {
        let keep = self
            .player
            .cached_snapshot()
            .current_track
            .as_ref()
            .and_then(|t| t.cover_url.clone());
        self.covers.trim_for_background(keep.as_deref());
        {
            let mut ac = self.artist_cache.lock().unwrap();
            ac.retain(|k, _| self.active_artist.as_deref() == Some(k.as_str()));
            ac.shrink_to_fit();
        }
        {
            let mut rt = self.remote_tracks.lock().unwrap();
            let active_bid = match self.collection {
                Some(CollectionKind::Remote { ref browse_id, .. }) => Some(browse_id.as_str()),
                _ => None,
            };
            rt.retain(|k, _| active_bid == Some(k.as_str()));
            rt.shrink_to_fit();
        }
        {
            let mut ae = self.artist_extra_songs.lock().unwrap();
            ae.retain(|k, _| self.active_artist.as_deref() == Some(k.as_str()));
            ae.shrink_to_fit();
        }
    }

    pub fn update(&mut self, root_ui: &mut egui::Ui) {
        let ctx = &root_ui.ctx().clone();
        if self.mini_close_requested.swap(false, Ordering::Relaxed) {
            self.show_mini = false;
        }
        if let Some(q) = GLOBAL_SHELL_QUEUE.get() {
            let mut g = q.lock().unwrap();
            while let Some(cmd) = g.pop_front() {
                self.shell_rx.lock().unwrap().push_back(cmd);
            }
        }
        while let Some(cmd) = self.shell_rx.lock().unwrap().pop_front() {
            match cmd {
                ShellCmd::ShowMain => {
                    self.show_mini = false;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                ShellCmd::ToggleMini => self.show_mini = !self.show_mini,
                ShellCmd::Quit => {
                    self.player.persist_session();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        self.covers.flush_uploads(ctx);
        let snap = self.player.cached_snapshot();
        let now_drop = ctx.input(|i| i.time);

        let mut desired_scripts = self.loaded_script_fonts;
        if let Some(ref ct) = snap.current_track {
            desired_scripts.scan_str(&ct.title);
            desired_scripts.scan_str(&ct.artist);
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

        let async_toast = self.pending_async_toast.lock().unwrap().take();
        if let Some(msg) = async_toast {
            self.show_toast(msg, now_drop);
        }

        let incoming_paths = crate::win_integration::drain_incoming_paths();
        if !incoming_paths.is_empty() {
            let mut local_files = Vec::new();
            let mut incoming_links = Vec::new();
            for p in incoming_paths {
                let s = p.to_string_lossy();
                if is_frf_share_link(&s) {
                    incoming_links.push(s.into_owned());
                } else {
                    local_files.push(p);
                }
            }
            if !local_files.is_empty() {
                self.queue_startup_paths(local_files);
            }
            if !incoming_links.is_empty() {
                self.queue_startup_links(incoming_links);
            }
        }

        let pending_links: Vec<String> = {
            let mut slot = self.pending_share_links.lock().unwrap();
            std::mem::take(&mut *slot)
        };
        for link in pending_links {
            self.handle_incoming_share_link(&link, ctx);
        }

        let pending_files = self.pending_local_files.lock().unwrap().take();
        if let Some(files) = pending_files {
            if !files.is_empty() {
                self.open_import_songs_modal(files, ctx);
            }
        }

        // Dynamic window title reflecting active track & play state
        let desired_title = if let Some(ref ct) = snap.current_track {
            let prefix = if snap.is_playing { "▶ " } else { "⏸ " };
            format!("{prefix}{} — {} · FRF Music", ct.title, ct.artist)
        } else {
            String::from("FRF Music")
        };
        if desired_title != self.last_window_title {
            self.last_window_title = desired_title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(desired_title));
        }

        // Drag & drop local audio files, entire music folders, or JSON sync/backup
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            let audio_files = collect_audio_files_recursive(&dropped);
            let json_files: Vec<std::path::PathBuf> = dropped
                .iter()
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                })
                .cloned()
                .collect();
            if !audio_files.is_empty() {
                self.open_import_songs_modal(audio_files, ctx);
            }
            if let Some(jp) = json_files.first() {
                if let Ok(raw) = std::fs::read_to_string(jp) {
                    if let Ok(n) = self.player.import_backup_json(&raw) {
                        self.show_toast(format!("Restored {n} entries from backup JSON"), now_drop);
                    } else if let Ok(sum) = self.player.import_sync_input(&raw, true) {
                        self.show_toast(
                            format!("Synced +{} playlists, +{} likes", sum.playlists_new, sum.likes_added),
                            now_drop,
                        );
                    }
                }
            }
        }

        // Mouse Back button (Extra1), Ctrl+K command palette & Ctrl+F global search shortcut
        let (mouse_back, ctrl_f, ctrl_k) = ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            (
                i.pointer.button_clicked(egui::PointerButton::Extra1),
                ctrl && i.key_pressed(egui::Key::F),
                ctrl && i.key_pressed(egui::Key::K),
            )
        });
        if mouse_back {
            self.navigate_back();
        } else if ctrl_k {
            if self.extra.cmd_palette_open {
                self.extra.cmd_palette_open = false;
            } else {
                self.open_command_palette();
            }
        } else if ctrl_f {
            self.nav = NavSection::Search;
            self.expanded_player = false;
            self.active_artist = None;
            self.collection = None;
            self.focus_search_next = true;
        }

        // Keyboard shortcuts (Space/K play/pause, Left/Right seek 5s, J seek -10s, Up/Down volume, Shift+N/P next/prev, S shuffle, R repeat, M mute, Shift+L like, L lyrics, Q queue, E equalizer, F fullscreen, / search, ? shortcuts, Alt+Left/Backspace back, H hide lyrics controls, Esc close)
        if !ctx.egui_wants_keyboard_input() {
            let (space, left, right, up, down, m_key, l_key, shift_l, q_key, f_key, s_key, r_key, h_key, e_key, b_key, j_key, k_key, slash_key, question_key, nav_back, n_next, p_prev, esc) =
                ctx.input(|i| {
                    let ctrl = i.modifiers.ctrl || i.modifiers.command;
                    let shift = i.modifiers.shift;
                    let alt = i.modifiers.alt;
                    (
                        i.key_pressed(egui::Key::Space),
                        i.key_pressed(egui::Key::ArrowLeft) && !ctrl && !alt,
                        i.key_pressed(egui::Key::ArrowRight) && !ctrl && !alt,
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::ArrowDown),
                        i.key_pressed(egui::Key::M),
                        i.key_pressed(egui::Key::L) && !shift && !ctrl,
                        shift && i.key_pressed(egui::Key::L),
                        i.key_pressed(egui::Key::Q),
                        i.key_pressed(egui::Key::F) && !ctrl,
                        i.key_pressed(egui::Key::S) && !ctrl,
                        i.key_pressed(egui::Key::R) && !ctrl,
                        i.key_pressed(egui::Key::H) && !ctrl && !alt,
                        i.key_pressed(egui::Key::E) && !ctrl && !alt,
                        i.key_pressed(egui::Key::B) && !ctrl && !alt,
                        i.key_pressed(egui::Key::J) && !ctrl && !alt,
                        i.key_pressed(egui::Key::K) && !ctrl && !alt,
                        i.key_pressed(egui::Key::Slash) && !shift && !ctrl && !alt,
                        !ctrl && !alt && ((shift && i.key_pressed(egui::Key::Slash)) || i.key_pressed(egui::Key::Questionmark)),
                        (alt && i.key_pressed(egui::Key::ArrowLeft)) || i.key_pressed(egui::Key::Backspace),
                        (shift && i.key_pressed(egui::Key::N)) || (ctrl && i.key_pressed(egui::Key::ArrowRight)),
                        (shift && i.key_pressed(egui::Key::P)) || (ctrl && i.key_pressed(egui::Key::ArrowLeft)),
                        i.key_pressed(egui::Key::Escape),
                    )
                });
            if esc {
                if self.context_menu.is_some() {
                    self.context_menu = None;
                } else if self.options_track.is_some() {
                    self.options_track = None;
                } else if self.playlist_picker_track.is_some() {
                    self.playlist_picker_track = None;
                    self.picker_show_create = false;
                    self.picker_new_name.clear();
                } else if self.import_playlist_open {
                    self.import_playlist_open = false;
                } else if self.eq_modal_open {
                    self.eq_modal_open = false;
                } else if self.stats_modal_open {
                    self.stats_modal_open = false;
                } else if self.health_modal_open {
                    self.health_modal_open = false;
                } else if self.shortcuts_modal_open {
                    self.shortcuts_modal_open = false;
                } else if self.close_top_extra_modal() {
                    // closed modal
                } else if self.expanded_player {
                    self.expanded_player = false;
                } else if self.settings_section.is_some() {
                    self.settings_section = None;
                }
            } else if question_key {
                self.shortcuts_modal_open = !self.shortcuts_modal_open;
            } else if slash_key {
                self.nav = NavSection::Search;
                self.expanded_player = false;
                self.active_artist = None;
                self.collection = None;
                self.focus_search_next = true;
            } else if nav_back {
                self.navigate_back();
            } else if h_key && self.extra.lyrics_fullscreen {
                self.extra.lyrics_fs_hide_controls = !self.extra.lyrics_fs_hide_controls;
                if self.extra.lyrics_fs_hide_controls {
                    self.show_toast("Buttons hidden. Press H to show them, Esc to close.", now_drop);
                }
            } else if space || k_key {
                self.player.toggle_play();
            } else if n_next {
                self.player.next_track();
            } else if p_prev {
                self.player.previous_track();
            } else if j_key {
                let (t, _) = self.player.live_timing(snap.duration);
                self.player.seek_to((t - 10.0).max(0.0));
            } else if left {
                let (t, _) = self.player.live_timing(snap.duration);
                self.player.seek_to((t - 5.0).max(0.0));
            } else if right {
                let (t, d) = self.player.live_timing(snap.duration);
                self.player.seek_to((t + 5.0).min(d.max(0.0)));
            } else if up {
                self.player.set_volume((snap.volume + 0.05).min(1.0));
            } else if down {
                self.player.set_volume((snap.volume - 0.05).max(0.0));
            } else if m_key {
                self.player.set_volume(if snap.volume <= 0.01 { 0.85 } else { 0.0 });
            } else if shift_l {
                if let Some(ref ct) = snap.current_track {
                    let was_fav = snap.favorites.iter().any(|id| id == &ct.id);
                    self.player.toggle_favorite(ct);
                    if !was_fav {
                        self.heart_pop_until = now_drop + 0.85;
                    }
                    self.show_toast(
                        if was_fav { "Removed from Favorites" } else { "Added to Favorites" },
                        now_drop,
                    );
                }
            } else if e_key {
                self.eq_modal_open = !self.eq_modal_open;
            } else if b_key {
                if let Some(ref ct) = snap.current_track {
                    let (t, _) = self.player.live_timing(snap.duration);
                    let bm = self.player.add_track_bookmark(&ct.id, t, None);
                    self.show_toast(format!("Bookmarked {}", bm.label), now_drop);
                }
            } else if s_key {
                let msg = self.player.cycle_shuffle_mode();
                self.show_toast(msg, now_drop);
            } else if r_key {
                self.player.toggle_repeat_mode();
            } else if l_key {
                if self.expanded_player {
                    self.expanded_right_tab = ExpandedRightTab::Lyrics;
                } else {
                    self.show_lyrics = !self.show_lyrics;
                }
            } else if q_key {
                if self.expanded_player {
                    self.expanded_right_tab = ExpandedRightTab::Queue;
                } else {
                    self.show_right_panel = true;
                    self.show_lyrics = false;
                }
            } else if f_key && snap.current_track.is_some() {
                self.expanded_player = !self.expanded_player;
            }
        }

        // Lazy "More like [Artist]" fetch when track changes (skipped in Offline-Only mode)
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

        // Frame timing & vinyl rotation
        let now = ctx.input(|i| i.time);
        let dt = if self.last_frame_time > 0.0 {
            (now - self.last_frame_time).clamp(0.0, 0.1) as f32
        } else {
            0.033
        };
        self.last_frame_time = now;
        let anim_mul = match snap.settings.animation_speed.as_str() {
            "calm" => 0.55_f32,
            "vivid" => 1.65_f32,
            _ => 1.0_f32,
        };
        let reduced_motion = snap.settings.reduced_motion;
        ctx.global_style_mut(|s| {
            s.animation_time = if reduced_motion {
                0.0
            } else {
                (0.20 / anim_mul).clamp(0.10, 0.36)
            };
        });
        let bg_anim = if reduced_motion {
            "off"
        } else {
            snap.settings.background_animation.as_str()
        };
        let anim_t = if reduced_motion {
            0.0_f32
        } else {
            (now as f32) * anim_mul
        };
        let is_minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        if !is_minimized {
            // Every redraw repaints the whole window on the CPU, so only go as fast
            // as what is moving needs, and much slower while another window is in use.
            let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
            let lyrics_visible = self.show_lyrics || self.expanded_player || self.extra.lyrics_fullscreen;
            let visualizer = !reduced_motion && snap.settings.visualizer_mode != "off";
            let vinyl = !reduced_motion && snap.settings.now_playing_art_style == "vinyl";
            if snap.is_playing && !reduced_motion {
                self.vinyl_angle = (self.vinyl_angle + dt * 0.52 * anim_mul) % std::f32::consts::TAU;
            }
            let frame_ms: Option<u64> = if snap.is_playing {
                Some(match (focused, lyrics_visible) {
                    (false, true) => 125, // lyrics may be read on a second screen
                    (false, false) => 1000,
                    _ if visualizer => 40,
                    (true, true) => 66,
                    _ if bg_anim != "off" || vinyl => 100,
                    _ => 250, // only the seek bar and clock move
                })
            } else if bg_anim != "off" && focused {
                Some(125)
            } else if snap.is_resolving {
                Some(100)
            } else {
                None
            };
            if let Some(ms) = frame_ms {
                ctx.request_repaint_after(std::time::Duration::from_millis(ms));
            }
        }

        // Live search autocomplete suggestions only (submission happens on Enter / click, matching SearchView.tsx)
        if let Some(t) = self.last_suggest_at {
            if self.player.offline_only() {
                self.last_suggest_at = None;
            } else if now - t >= 0.18 {
                self.last_suggest_at = None;
                let q = self.search_input.trim().to_string();
                if !q.is_empty() && self.suggest_query_sent != q {
                    self.suggest_query_sent = q.clone();
                    let my_sug_gen = self.suggest_gen.fetch_add(1, Ordering::Relaxed) + 1;
                    let sug_gen_ref = self.suggest_gen.clone();
                    let p = self.player.clone();
                    let sug = self.suggestions.clone();
                    let prev_arc = self.suggestion_previews.clone();
                    let egui_ctx = ctx.clone();
                    self.player.runtime.spawn(async move {
                        let (list, previews) = p.youtube.search_suggestions_rich(&q).await;
                        // Race-guard: ignore stale responses if user kept typing.
                        if sug_gen_ref.load(Ordering::Relaxed) == my_sug_gen {
                            *sug.lock().unwrap() = (q.clone(), list);
                            *prev_arc.lock().unwrap() = (q, previews);
                        }
                        egui_ctx.request_repaint();
                    });
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }

        // Active cover + theme palette + Liquid Glass override
        let cur_cover = snap
            .current_track
            .as_ref()
            .and_then(|t| t.cover_url.as_deref())
            .and_then(|u| self.covers.get_large(ctx, u));
        let art_palette = cur_cover.as_ref().map(|(_, p)| *p);
        let mut palette = resolve_palette(&snap.settings, art_palette.map(|a| a.accent));
        crate::win_integration::update_app_icon_colors(
            [palette.highlight.r(), palette.highlight.g(), palette.highlight.b()],
            [palette.text_inverse.r(), palette.text_inverse.g(), palette.text_inverse.b()],
        );
        let liquid_glass = snap.settings.liquid_glass.unwrap_or(false);
        if liquid_glass && palette.is_light() {
            palette.surface = Color32::from_rgba_unmultiplied(255, 255, 255, 190);
            palette.card = Color32::from_rgba_unmultiplied(235, 237, 242, 200);
        } else if liquid_glass {
            palette.surface = Color32::from_rgba_unmultiplied(18, 18, 22, 165);
            palette.card = Color32::from_rgba_unmultiplied(36, 36, 44, 175);
            palette.border = Color32::from_white_alpha(36);
        }
        apply_egui_visuals(ctx, &palette);

        // Fullscreen lyrics covers the whole window, title bar included.
        if !self.extra.lyrics_fullscreen {
            draw_title_bar(root_ui, &palette);
        }

        // Fetch lyrics if visible (using live decoded duration so the matching recording version is selected)
        if self.show_lyrics || self.expanded_player || self.extra.lyrics_fullscreen {
            if let Some(ref ct) = snap.current_track {
                let (_, live_d) = self.player.live_timing(snap.duration);
                self.ensure_lyrics_loaded(ct, live_d, ctx);
            }
        }

        // Floating Mini Player detached window
        self.render_mini_viewport(
            ctx,
            &snap,
            &palette,
            cur_cover.as_ref().map(|(t, _)| t),
            art_palette,
        );

        // Fullscreen lyrics owns the whole window, so nothing else is drawn behind it.
        if self.extra.lyrics_fullscreen && snap.current_track.is_some() {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(palette.primary))
                .show_inside(root_ui, |_| {});
            self.render_modals(ctx, &snap, &palette);
            return;
        }

        // First launch: the welcome page takes the window until finished or skipped.
        if self.extra.welcome_open {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(palette.primary))
                .show_inside(root_ui, |ui| self.draw_welcome_page(ui, &palette));
            return;
        }

        // Fullscreen Expanded Now Playing Screen
        if self.expanded_player && snap.current_track.is_some() {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(palette.primary))
                .show_inside(root_ui, |ui| {
                    let full_r = ui.max_rect();
                    paint_animated_background(
                        ui.painter(),
                        full_r,
                        bg_anim,
                        liquid_glass,
                        art_palette,
                        &palette,
                        anim_t,
                    );
                    self.draw_expanded_player(
                        ui,
                        ctx,
                        &snap,
                        &palette,
                        cur_cover.as_ref().map(|(t, _)| t),
                        art_palette,
                        now as f32,
                    );
                });
            self.render_modals(ctx, &snap, &palette);
            return;
        } else {
            self.expanded_drag_y = 0.0;
        }

        // Standard Desktop Layout (Left Sidebar + Right Player + Optional Bottom Bar + Center)
        let prev_sidebar_open = self.sidebar_open;
        let prev_right_open = self.show_right_panel;
        let mut layout_dirty = false;

        if self.sidebar_open {
            let resp = egui::Panel::left("frf_sidebar")
                .resizable(true)
                .default_size(self.sidebar_width)
                .size_range(180.0..=380.0)
                .frame(
                    egui::Frame::NONE
                        .fill(palette.surface)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .inner_margin(egui::Margin::symmetric(12, 14)),
                )
                .show_inside(root_ui, |ui| {
                    self.draw_sidebar_full(ui, ctx, &snap, &palette);
                });
            let measured_w = resp.response.rect.width().clamp(180.0, 380.0);
            if (measured_w - self.sidebar_width).abs() > 2.0 && !ctx.input(|i| i.pointer.any_down()) {
                self.sidebar_width = measured_w;
                layout_dirty = true;
            }
        } else {
            egui::Panel::left("frf_sidebar_slim")
                .resizable(false)
                .exact_size(58.0)
                .frame(
                    egui::Frame::NONE
                        .fill(palette.surface)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .inner_margin(egui::Margin::symmetric(8, 12)),
                )
                .show_inside(root_ui, |ui| {
                    self.draw_sidebar_slim(ui, &palette);
                });
        }

        if self.show_right_panel {
            let resp = egui::Panel::right("frf_now_playing")
                .resizable(true)
                .default_size(self.player_width)
                .size_range(260.0..=560.0)
                .frame(
                    egui::Frame::NONE
                        .fill(palette.surface)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .inner_margin(egui::Margin::symmetric(18, 14)),
                )
                .show_inside(root_ui, |ui| {
                    self.draw_now_playing_panel(
                        ui,
                        ctx,
                        &snap,
                        &palette,
                        cur_cover.as_ref().map(|(t, _)| t),
                        art_palette,
                        now as f32,
                    );
                });
            let measured_w = resp.response.rect.width().clamp(260.0, 560.0);
            if (measured_w - self.player_width).abs() > 2.0 && !ctx.input(|i| i.pointer.any_down()) {
                self.player_width = measured_w;
                layout_dirty = true;
            }
        }

        if self.sidebar_open != prev_sidebar_open || self.show_right_panel != prev_right_open || layout_dirty {
            self.persist_pc_layout();
        }

        if !self.show_right_panel && snap.current_track.is_some() {
            egui::Panel::bottom("frf_bottom_mini_bar")
                .resizable(false)
                .exact_size(66.0)
                .frame(
                    egui::Frame::NONE
                        .fill(palette.primary)
                        .stroke(Stroke::new(1.0_f32, palette.border)),
                )
                .show_inside(root_ui, |ui| {
                    self.draw_bottom_mini_bar(
                        ui,
                        &snap,
                        &palette,
                        cur_cover.as_ref().map(|(t, _)| t),
                        art_palette,
                        now as f32,
                    );
                });
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette.primary)
                    .inner_margin(egui::Margin::symmetric(22, 16)),
            )
            .show_inside(root_ui, |ui| {
                let bg_r = ui.max_rect().expand(22.0);
                if let Some(ref wp_path) = snap.settings.background_image {
                    if let Some((tex_id, tex_size, _next_delay)) = self.covers.get_background(ctx, wp_path) {
                        paint_background_texture(ui.painter(), bg_r, tex_id, tex_size);
                        let alpha = ((1.0 - snap.settings.overlay_transparency).clamp(0.15, 0.92) * 255.0) as u8;
                        ui.painter().rect_filled(bg_r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(palette.primary.r(), palette.primary.g(), palette.primary.b(), alpha));
                    }
                }
                if liquid_glass || bg_anim != "off" {
                    paint_animated_background(
                        ui.painter(),
                        bg_r,
                        bg_anim,
                        liquid_glass,
                        art_palette,
                        &palette,
                        anim_t,
                    );
                }
                self.draw_center(ui, ctx, &snap, &palette, now as f32);
            });

        self.render_modals(ctx, &snap, &palette);
    }

    fn render_mini_viewport(
        &self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        palette: &ThemePalette,
        cur_cover_tex: Option<&CoverArt>,
        art_palette: Option<ArtPalette>,
    ) {
        if !self.show_mini {
            return;
        }
        let player_m = self.player.clone();
        let snap_m = snap.clone();
        let covers_m = self.covers.clone();
        let pal_m = *palette;
        let cur_tex = cur_cover_tex.cloned();
        let art_m = art_palette;
        let close_flag2 = self.mini_close_requested.clone();

        ctx.show_viewport_deferred(
            ViewportId::from_hash_of("frf_mini_viewport"),
            ViewportBuilder::default()
                .with_title("FRF Mini")
                .with_inner_size([360.0, 120.0])
                .with_resizable(false)
                .with_decorations(false)
                .with_always_on_top()
                .with_taskbar(false),
            move |m_ui, _| {
                let m_ctx = m_ui.ctx().clone();
                apply_egui_visuals(&m_ctx, &pal_m);
                covers_m.flush_uploads(&m_ctx);
                if m_ctx.input(|i| i.viewport().close_requested()) {
                    close_flag2.store(true, Ordering::Relaxed);
                    m_ctx.request_repaint_of(ViewportId::ROOT);
                    return;
                }
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::NONE
                            .fill(pal_m.primary)
                            .stroke(Stroke::new(1.0_f32, with_alpha(pal_m.text_primary, 28)))
                            .inner_margin(12.0),
                    )
                    .show_inside(m_ui, |ui| {
                        let bg_rect = ui.max_rect();
                        if snap_m.settings.album_art_colors.unwrap_or(true) {
                            if let Some(ap) = art_m {
                                paint_horizontal_gradient(
                                    ui.painter(),
                                    bg_rect.expand(12.0),
                                    pal_m.art_tint(ap.dark, ap.rgb),
                                    pal_m.primary,
                                );
                            }
                        }
                        let drag = ui.interact(bg_rect, Id::new("mini_drag"), Sense::drag());
                        if drag.drag_started() {
                            m_ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                        ui.horizontal(|ui| {
                            let (art_r, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                            paint_rounded_cover(
                                ui.painter(),
                                art_r,
                                8.0,
                                cur_tex.as_ref(),
                                pal_m.card,
                                pal_m.text_secondary,
                            );
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.set_width(205.0);
                                let title = snap_m
                                    .current_track
                                    .as_ref()
                                    .map(|t| t.title.as_str())
                                    .unwrap_or("Nothing playing");
                                let artist = snap_m
                                    .current_track
                                    .as_ref()
                                    .map(|t| t.artist.as_str())
                                    .unwrap_or("");
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(title).strong().size(14.0).color(pal_m.text_primary),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(artist).size(12.0).color(pal_m.text_secondary),
                                    )
                                    .truncate(),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                if icon_btn(
                                    ui,
                                    "mini_close",
                                    Icon::Close,
                                    26.0,
                                    15.0,
                                    pal_m.text_secondary,
                                    pal_m.card,
                                )
                                .on_hover_text("Close mini player")
                                .clicked()
                                {
                                    close_flag2.store(true, Ordering::Relaxed);
                                    m_ctx.request_repaint_of(ViewportId::ROOT);
                                }
                                if icon_btn(
                                    ui,
                                    "mini_restore",
                                    Icon::Maximize,
                                    26.0,
                                    14.0,
                                    pal_m.text_secondary,
                                    pal_m.card,
                                )
                                .on_hover_text("Back to full window")
                                .clicked()
                                {
                                    close_flag2.store(true, Ordering::Relaxed);
                                    m_ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(true));
                                    m_ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
                                    m_ctx.request_repaint_of(ViewportId::ROOT);
                                }
                                if let Some(ref ct) = snap_m.current_track {
                                    let is_fav = snap_m.favorites.iter().any(|id| id == &ct.id);
                                    if icon_btn(
                                        ui,
                                        "mini_fav",
                                        Icon::Heart { filled: is_fav },
                                        26.0,
                                        14.0,
                                        if is_fav { pal_m.highlight } else { pal_m.text_secondary },
                                        pal_m.card,
                                    )
                                    .on_hover_text("Like / Unlike")
                                    .clicked()
                                    {
                                        player_m.toggle_favorite(ct);
                                    }
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let (m_time, m_dur) = player_m.live_timing(snap_m.duration);
                            let pct = if m_dur > 0.0 {
                                (m_time / m_dur).clamp(0.0, 1.0) as f32
                            } else {
                                0.0
                            };
                            let (bar_rect, bar_resp) =
                                ui.allocate_exact_size(Vec2::new(190.0, 10.0), Sense::click());
                            let cy = bar_rect.center().y;
                            ui.painter().rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(bar_rect.left(), cy - 2.0),
                                    Pos2::new(bar_rect.right(), cy + 2.0),
                                ),
                                CornerRadius::same(2),
                                Color32::from_white_alpha(38),
                            );
                            ui.painter().rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(bar_rect.left(), cy - 2.0),
                                    Pos2::new(bar_rect.left() + bar_rect.width() * pct, cy + 2.0),
                                ),
                                CornerRadius::same(2),
                                pal_m.highlight,
                            );
                            if bar_resp.clicked() && m_dur > 0.0 {
                                if let Some(pos) = bar_resp.interact_pointer_pos() {
                                    let ratio = ((pos.x - bar_rect.left()) / bar_rect.width())
                                        .clamp(0.0, 1.0) as f64;
                                    player_m.seek_to(ratio * m_dur);
                                }
                            }
                            if icon_btn(
                                ui,
                                "mini_prev",
                                Icon::SkipBack,
                                28.0,
                                16.0,
                                pal_m.text_primary,
                                pal_m.card,
                            )
                            .clicked()
                            {
                                player_m.previous_track();
                            }
                            let pp = if snap_m.is_playing { Icon::Pause } else { Icon::Play };
                            if accent_circle_btn(ui, "mini_pp", pp, 32.0, &pal_m).clicked() {
                                player_m.toggle_play();
                            }
                            if icon_btn(
                                ui,
                                "mini_next",
                                Icon::SkipForward,
                                28.0,
                                16.0,
                                pal_m.text_primary,
                                pal_m.card,
                            )
                            .clicked()
                            {
                                player_m.next_track();
                            }
                        });
                    });
                if snap_m.is_playing {
                    m_ctx.request_repaint_after(std::time::Duration::from_millis(80));
                }
            },
        );
    }

    fn render_modals(&mut self, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette) {
        // Add-to-Playlist modal (matching AddToPlaylistModal.tsx: inline create, ✓ ADDED badges, multi-add)
        if let Some(track_to_add) = self.playlist_picker_track.clone() {
            let sub = format!("{} — {}", track_to_add.title, track_to_add.artist);
            let should_close = show_modal_dialog(
                ctx,
                "add_to_playlist_modal",
                Some(Icon::ListPlus),
                "Add to Playlist",
                Some(&sub),
                430.0,
                540.0,
                pal,
                |ui, close| {
                    if self.picker_show_create {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.picker_new_name)
                                .hint_text("New Playlist Name...")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        let submit_enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let save_clicked = pill_btn(ui, "CREATE & SAVE", true, pal).clicked();
                                if (save_clicked || submit_enter) && !self.picker_new_name.trim().is_empty() {
                                    let name = self.picker_new_name.trim().to_string();
                                    self.player.create_playlist_with_track(&name, &track_to_add);
                                    self.picker_new_name.clear();
                                    self.picker_show_create = false;
                                }
                                if pill_btn(ui, "Cancel", false, pal).clicked() {
                                    self.picker_show_create = false;
                                    self.picker_new_name.clear();
                                }
                            });
                        });
                    } else {
                        let (cr, cresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                        ui.painter().rect_filled(cr, CornerRadius::same(12), pal.card);
                        ui.painter().rect_stroke(
                            cr,
                            CornerRadius::same(12),
                            Stroke::new(1.0_f32, if cresp.hovered() { pal.highlight } else { pal.border }),
                            egui::StrokeKind::Inside,
                        );
                        icons::paint(
                            ui.painter(),
                            Icon::Plus,
                            Pos2::new(cr.center().x - 84.0, cr.center().y),
                            14.0,
                            pal.text_primary,
                        );
                        ui.painter().text(
                            Pos2::new(cr.center().x + 8.0, cr.center().y),
                            egui::Align2::CENTER_CENTER,
                            "CREATE NEW PLAYLIST",
                            egui::FontId::proportional(12.0),
                            pal.text_primary,
                        );
                        if cresp.clicked() {
                            self.picker_show_create = true;
                        }
                    }

                    ui.add_space(10.0);
                    if snap.playlists.is_empty() {
                        ui.add_space(12.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("No custom playlists created yet.")
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.add_space(12.0);
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("atp_playlists_scroll")
                            .max_height(340.0)
                            .show(ui, |ui| {
                                for pl in &snap.playlists {
                                    let already = pl.track_ids.iter().any(|id| id == &track_to_add.id);
                                    let (rr, rresp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 50.0),
                                        if already { Sense::hover() } else { Sense::click() },
                                    );
                                    let bg = if already { pal.surface } else { pal.card };
                                    let bdr = if already || rresp.hovered() { pal.highlight } else { pal.border };
                                    ui.painter().rect_filled(rr, CornerRadius::same(12), bg);
                                    ui.painter().rect_stroke(
                                        rr,
                                        CornerRadius::same(12),
                                        Stroke::new(1.0_f32, bdr),
                                        egui::StrokeKind::Inside,
                                    );
                                    icons::paint(
                                        ui.painter(),
                                        Icon::ListMusic,
                                        Pos2::new(rr.left() + 20.0, rr.center().y),
                                        15.0,
                                        if already { pal.highlight } else { pal.text_secondary },
                                    );
                                    let name_w = (rr.width() - 134.0).max(80.0);
                                    let ng = elided_galley(ui.painter(), pl.name.clone(), 13.5, pal.text_primary, name_w, 1);
                                    ui.painter().galley(
                                        Pos2::new(rr.left() + 38.0, rr.center().y - ng.size().y * 0.92),
                                        ng,
                                        pal.text_primary,
                                    );
                                    ui.painter().text(
                                        Pos2::new(rr.left() + 38.0, rr.center().y + 9.0),
                                        egui::Align2::LEFT_CENTER,
                                        format!("{} tracks", pl.track_ids.len()),
                                        egui::FontId::proportional(11.0),
                                        pal.text_secondary,
                                    );
                                    if already {
                                        let badge = Rect::from_min_max(
                                            Pos2::new(rr.right() - 78.0, rr.center().y - 11.0),
                                            Pos2::new(rr.right() - 10.0, rr.center().y + 11.0),
                                        );
                                        ui.painter().rect_filled(badge, CornerRadius::same(6), pal.highlight);
                                        icons::paint(
                                            ui.painter(),
                                            Icon::Check,
                                            Pos2::new(badge.left() + 12.0, badge.center().y),
                                            11.0,
                                            pal.text_inverse,
                                        );
                                        ui.painter().text(
                                            Pos2::new(badge.left() + 22.0, badge.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            "ADDED",
                                            egui::FontId::proportional(10.5),
                                            pal.text_inverse,
                                        );
                                    } else {
                                        ui.painter().text(
                                            Pos2::new(rr.right() - 14.0, rr.center().y),
                                            egui::Align2::RIGHT_CENTER,
                                            "+ ADD",
                                            egui::FontId::proportional(11.5),
                                            if rresp.hovered() { pal.highlight } else { pal.text_secondary },
                                        );
                                        if rresp.clicked() {
                                            self.player.add_track_to_playlist(&pl.id, &track_to_add);
                                        }
                                    }
                                    ui.add_space(6.0);
                                }
                            });
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill_btn(ui, "Done", false, pal).clicked() {
                            *close = true;
                        }
                    });
                },
            );
            if should_close {
                self.playlist_picker_track = None;
                self.picker_show_create = false;
                self.picker_new_name.clear();
            }
        }

        // Track Options Modal (MoreVertical ⋮ menu matching TrackOptionsMenuModal.tsx)
        if let Some((opt_track, opt_pid)) = self.options_track.clone() {
            let mut close = false;
            let is_fav = snap.favorites.iter().any(|id| id == &opt_track.id);
            let is_dl = snap.downloads.iter().any(|id| id == &opt_track.id);
            let screen = ctx.content_rect();
            let modal_w = 350.0_f32.min((screen.width() - 36.0).max(260.0));
            let modal_max_h = (screen.height() * 0.82).clamp(320.0, 640.0);
            let frame = egui::Frame::NONE
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(22))
                .inner_margin(egui::Margin::same(16))
                .shadow(egui::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 4,
                    color: Color32::from_black_alpha(150),
                });
            let mresp = egui::Modal::new(Id::new("track_options_modal"))
                .backdrop_color(Color32::from_black_alpha(178))
                .frame(frame)
                .show(ctx, |ui| {
                    ui.set_width(modal_w - 32.0);
                    ui.horizontal(|ui| {
                        let tex = opt_track
                            .cover_url
                            .as_deref()
                            .and_then(|u| self.covers.get(ctx, u))
                            .map(|(t, _)| t);
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                        paint_rounded_cover(ui.painter(), r, 8.0, tex.as_ref(), pal.card, pal.text_secondary);
                        ui.vertical(|ui| {
                            ui.set_max_width(modal_w - 128.0);
                            ui.add(egui::Label::new(RichText::new(&opt_track.title).strong().size(14.5)).truncate());
                            ui.add(egui::Label::new(RichText::new(&opt_track.artist).size(12.5).color(pal.text_secondary)).truncate());
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_btn(ui, "opt_close", Icon::Close, 28.0, 14.0, pal.text_secondary, pal.card).clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);

                    egui::ScrollArea::vertical()
                        .id_salt("track_options_scroll")
                        .max_height((modal_max_h - 90.0).max(200.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if modal_menu_row(ui, "opt_play", Icon::Play, "Play now", false, pal).clicked() {
                                self.player.play_with_radio(opt_track.clone(), vec![opt_track.clone()]);
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_pnext", Icon::SkipForward, "Play next", false, pal).clicked() {
                                self.player.play_next(opt_track.clone());
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_addq", Icon::Plus, "Add to queue", false, pal).clicked() {
                                self.player.add_to_queue(opt_track.clone());
                                close = true;
                            }
                            if opt_track.youtube_id.is_some()
                                && modal_menu_row(ui, "opt_radio", Icon::Radio, "Start song radio", false, pal).clicked()
                            {
                                self.player.start_radio(opt_track.clone());
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_artist", Icon::User, &format!("Go to {}", opt_track.artist), false, pal).clicked() {
                                let a = opt_track.artist.clone();
                                close = true;
                                self.open_artist(&a, ctx);
                            }
                            if !opt_track.album.trim().is_empty()
                                && opt_track.album != "YouTube Music"
                                && opt_track.album != "Local Files"
                                && modal_menu_row(ui, "opt_album", Icon::Disc, &format!("Go to album ({})", opt_track.album), false, pal).clicked()
                            {
                                self.open_album_collection(&opt_track.album, snap);
                                self.nav = NavSection::Library;
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_pl", Icon::ListPlus, "Add to playlist", false, pal).clicked() {
                                self.playlist_picker_track = Some(opt_track.clone());
                                close = true;
                            }
                            if modal_menu_row(
                                ui,
                                "opt_fav",
                                Icon::Heart { filled: is_fav },
                                if is_fav { "Remove from Favorites" } else { "Add to Favorites" },
                                false,
                                pal,
                            )
                            .clicked()
                            {
                                self.player.toggle_favorite(&opt_track);
                                close = true;
                            }
                            if modal_menu_row(
                                ui,
                                "opt_dl",
                                if is_dl { Icon::Check } else { Icon::Download },
                                if is_dl { "Remove offline download" } else { "Download for offline" },
                                false,
                                pal,
                            )
                            .clicked()
                            {
                                if is_dl {
                                    self.player.remove_download(&opt_track.id);
                                } else {
                                    self.player.download_track(opt_track.clone());
                                }
                                close = true;
                            }
                            if opt_track.youtube_id.is_some() && modal_menu_row(ui, "opt_video", Icon::Video, "Watch video", false, pal).clicked() {
                                self.watch_video(ctx, &opt_track);
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_open_yt", Icon::Play, "Open in YouTube", false, pal).clicked() {
                                let yt_url = if let Some(ref yt) = opt_track.youtube_id {
                                    format!("https://www.youtube.com/watch?v={yt}")
                                } else {
                                    format!(
                                        "https://www.youtube.com/results?search_query={}",
                                        format!("{} {}", opt_track.artist, opt_track.title).replace(' ', "+")
                                    )
                                };
                                ctx.open_url(egui::OpenUrl::new_tab(yt_url));
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_share", Icon::Share, "Copy share link", false, pal).clicked() {
                                ctx.copy_text(song_share_url(&opt_track));
                                self.show_toast("Copied song share link!", ctx.input(|i| i.time));
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_edit_meta", Icon::Edit, "Edit track info...", false, pal).clicked() {
                                self.open_edit_track_modal(&opt_track);
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_cover", Icon::ImagePlus, "Change picture...", false, pal).clicked() {
                                let old_c = opt_track.cover_url.clone();
                                let tid = opt_track.id.clone();
                                let p = self.player.clone();
                                let covers = self.covers.clone();
                                let egui_ctx = ctx.clone();
                                std::thread::spawn(move || {
                                    if let Some(img) = run_win_open_image_dialog("Choose Track Picture") {
                                        if let Some(o) = old_c {
                                            covers.evict(&o);
                                        }
                                        let path_str = img.to_string_lossy().into_owned();
                                        covers.evict(&path_str);
                                        p.set_track_cover(&tid, Some(path_str));
                                        egui_ctx.request_repaint();
                                    }
                                });
                                close = true;
                            }
                            if self.player.has_custom_track_cover(&opt_track.id)
                                && modal_menu_row(ui, "opt_cover_rst", Icon::Refresh, "Use original picture", false, pal).clicked()
                            {
                                if let Some(ref o) = opt_track.cover_url {
                                    self.covers.evict(o);
                                }
                                self.player.set_track_cover(&opt_track.id, None);
                                close = true;
                            }
                            if modal_menu_row(ui, "opt_sleep", Icon::Timer, "Sleep timer", false, pal).clicked() {
                                self.options_show_sleep = !self.options_show_sleep;
                            }
                            if self.options_show_sleep {
                                ui.horizontal_wrapped(|ui| {
                                    for (mins, lbl) in [(0, "Off"), (15, "15m"), (30, "30m"), (60, "60m"), (-1, "End of song")] {
                                        let act = snap.settings.sleep_timer_minutes == mins;
                                        if pill_btn(ui, lbl, act, pal).clicked() {
                                            let next = if act && mins != 0 { 0 } else { mins };
                                            self.player.set_sleep_timer(next);
                                        }
                                    }
                                });
                            }
                            if modal_menu_row(ui, "opt_info", Icon::Info, "Song details", false, pal).clicked() {
                                self.options_show_info = !self.options_show_info;
                            }
                            if self.options_show_info {
                                let is_cur_opt = snap
                                    .current_track
                                    .as_ref()
                                    .is_some_and(|c| c.id == opt_track.id);
                                let plays = snap.play_counts.get(&opt_track.id).copied().unwrap_or(0);
                                let disk_path = self.player.track_disk_path(&opt_track);
                                let disk_sz = self.player.track_disk_size_bytes(&opt_track);
                                let active_info = if is_cur_opt {
                                    self.player.current_stream_info()
                                } else {
                                    None
                                };
                                let active_src = if is_cur_opt {
                                    self.player.current_stream_source()
                                } else {
                                    None
                                };
                                let src_desc = if let Some(ref s) = active_src {
                                    match disk_sz {
                                        Some(sz) => format!("{s} ({})", format_file_size(sz)),
                                        None => s.clone(),
                                    }
                                } else if opt_track.is_local.unwrap_or(false) {
                                    match disk_sz {
                                        Some(sz) => format!("Local File ({})", format_file_size(sz)),
                                        None => "Local File".into(),
                                    }
                                } else if snap.downloads.iter().any(|id| id == &opt_track.id) {
                                    match disk_sz {
                                        Some(sz) => format!("Downloaded Offline ({})", format_file_size(sz)),
                                        None => "Downloaded Offline".into(),
                                    }
                                } else if opt_track.youtube_id.is_some() {
                                    "YouTube Stream".into()
                                } else {
                                    "Remote Stream".into()
                                };
                                egui::Frame::NONE
                                    .fill(pal.card)
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(10.0)
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(format!("Artist: {}", opt_track.artist)).size(12.0));
                                        if !opt_track.album.trim().is_empty() {
                                            ui.label(RichText::new(format!("Album: {}", opt_track.album)).size(12.0));
                                        }
                                        if let Some(ref g) = opt_track.genre {
                                            if !g.trim().is_empty() {
                                                ui.label(RichText::new(format!("Genre: {g}")).size(12.0));
                                            }
                                        }
                                        ui.label(
                                            RichText::new(format!(
                                                "Duration: {} · Played {}×",
                                                format_time(opt_track.duration),
                                                plays
                                            ))
                                            .size(12.0),
                                        );
                                        ui.label(RichText::new(format!("Source: {src_desc}")).size(12.0).color(pal.highlight));
                                        if let Some(ref info) = active_info {
                                            let detail = info.detail_line();
                                            if !detail.is_empty() {
                                                ui.label(RichText::new(format!("Audio: {detail}")).size(11.5).color(pal.text_secondary));
                                            }
                                        }
                                        if let Some(ref path_str) = disk_path {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("File: {path_str}"))
                                                        .size(10.5)
                                                        .color(pal.text_secondary),
                                                )
                                                .truncate(),
                                            );
                                        }
                                        ui.label(RichText::new(format!("ID: {}", opt_track.id)).size(10.5).color(pal.text_secondary));
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            if let Some(ref path_str) = disk_path {
                                                if pill_btn(ui, "Show in Folder", false, pal).clicked() {
                                                    reveal_file_in_explorer(std::path::Path::new(path_str));
                                                }
                                            }
                                            if pill_btn(ui, "Copy ID", false, pal).clicked() {
                                                ctx.copy_text(opt_track.id.clone());
                                                self.show_toast("Copied track ID.", ctx.input(|i| i.time));
                                            }
                                        });
                                    });
                            }
                            if let Some(ref pid) = opt_pid {
                                if modal_menu_row(ui, "opt_rm_pl", Icon::Trash, "Remove from this playlist", true, pal).clicked() {
                                    self.player.remove_track_from_playlist(pid, &opt_track.id);
                                    close = true;
                                }
                            }
                            if snap.tracks.iter().any(|t| t.id == opt_track.id)
                                && modal_menu_row(ui, "opt_rm_lib", Icon::Trash, "Remove from library", true, pal).clicked()
                            {
                                self.player.remove_track_from_library(&opt_track.id);
                                self.show_toast("Removed song from library.", ctx.input(|i| i.time));
                                close = true;
                            }
                        });
                });
            if close || (mresp.is_top_modal && mresp.backdrop_response.clicked()) {
                self.options_track = None;
                self.options_show_sleep = false;
                self.options_show_info = false;
            }
        }

        if self.eq_modal_open {
            let lang = snap.settings.language.as_str();
            let should_close = show_modal_dialog(
                ctx,
                "eq_modal_dialog",
                Some(Icon::Sliders),
                i18n::tr(lang, "Equalizer"),
                Some("5-band parametric EQ, stereo balance, mono & device profiles"),
                610.0,
                700.0,
                pal,
                |ui, _close| {
                    self.draw_equalizer_body(ui, snap, pal);
                },
            );
            if should_close {
                self.eq_modal_open = false;
            }
        }

        if self.stats_modal_open {
            let should_close = show_modal_dialog(
                ctx,
                "stats_modal_dialog",
                Some(Icon::BarChart),
                "Listening Stats",
                Some("Time played, 14-day activity, streaks & top artists"),
                620.0,
                640.0,
                pal,
                |ui, _close| {
                    self.draw_listening_stats_body(ui, pal);
                },
            );
            if should_close {
                self.stats_modal_open = false;
            }
        }

        if self.health_modal_open {
            let should_close = show_modal_dialog(
                ctx,
                "health_modal_dialog",
                Some(Icon::Activity),
                "Playback Health",
                Some("Live telemetry, stream diagnostics & connection check"),
                590.0,
                600.0,
                pal,
                |ui, _close| {
                    self.draw_playback_health_body(ui, snap, pal);
                },
            );
            if should_close {
                self.health_modal_open = false;
            }
        }

        if self.shortcuts_modal_open {
            let should_close = show_modal_dialog(
                ctx,
                "shortcuts_modal_dialog",
                Some(Icon::Info),
                "Keyboard Shortcuts & Tips",
                Some("Press ? anytime to toggle this reference"),
                560.0,
                600.0,
                pal,
                |ui, _close| {
                    self.draw_shortcuts_modal_body(ui, pal);
                },
            );
            if should_close {
                self.shortcuts_modal_open = false;
            }
        }

        self.render_extra_modals(ctx, snap, pal, ctx.input(|i| i.time));
        self.draw_context_menu(ctx, snap, pal);
    }

    fn draw_context_menu(&mut self, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette) {
        let Some((anchor, opened_frame, target)) = self.context_menu.clone() else {
            return;
        };
        let now_s = ctx.input(|i| i.time);
        let screen = ctx.content_rect();
        let menu_w = 224.0_f32;
        let est_h = match &target {
            ContextMenuTarget::Track { playlist_id, .. } => if playlist_id.is_some() { 410.0 } else { 378.0 },
            ContextMenuTarget::SidebarPlaylist(_) => 348.0,
            ContextMenuTarget::QueueItem { .. } => 270.0,
        };
        let px = anchor.x.clamp(screen.left() + 8.0, (screen.right() - menu_w - 8.0).max(screen.left() + 8.0));
        let py = anchor.y.clamp(screen.top() + 8.0, (screen.bottom() - est_h - 8.0).max(screen.top() + 8.0));

        let mut close_menu = false;
        let area_resp = egui::Area::new(Id::new("frf_floating_context_menu"))
            .order(egui::Order::Tooltip)
            .fixed_pos(Pos2::new(px, py))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(6))
                    .shadow(egui::Shadow {
                        offset: [0, 10],
                        blur: 28,
                        spread: 2,
                        color: Color32::from_black_alpha(155),
                    })
                    .show(ui, |ui| {
                        ui.set_width(menu_w - 12.0);
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);

                        match target {
                            ContextMenuTarget::Track { track, list, idx, playlist_id } => {
                                let is_fav = snap.favorites.iter().any(|id| id == &track.id);
                                let is_dl = snap.downloads.iter().any(|id| id == &track.id);
                                ui.horizontal(|ui| {
                                    ui.add_space(6.0);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(menu_w - 28.0);
                                        ui.add(egui::Label::new(RichText::new(&track.title).strong().size(12.5).color(pal.text_primary)).truncate());
                                        ui.add(egui::Label::new(RichText::new(&track.artist).size(11.0).color(pal.text_secondary)).truncate());
                                    });
                                });
                                ui.add_space(2.0);
                                ui.separator();

                                if context_menu_row(ui, "cm_play", Icon::Play, "Play now", false, pal).clicked() {
                                    if !list.is_empty() && idx < list.len() {
                                        self.player.play_queue(list, idx);
                                    } else {
                                        self.player.play_with_radio(track.clone(), vec![track.clone()]);
                                    }
                                    close_menu = true;
                                }
                                if context_menu_row(ui, "cm_next", Icon::SkipForward, "Play next", false, pal).clicked() {
                                    self.player.play_next(track.clone());
                                    self.show_toast("Will play next", now_s);
                                    close_menu = true;
                                }
                                if context_menu_row(ui, "cm_q", Icon::Plus, "Add to queue", false, pal).clicked() {
                                    self.player.add_to_queue(track.clone());
                                    self.show_toast("Added to queue", now_s);
                                    close_menu = true;
                                }
                                if track.youtube_id.is_some()
                                    && context_menu_row(ui, "cm_radio", Icon::Radio, "Start song radio", false, pal).clicked()
                                {
                                    self.player.start_radio(track.clone());
                                    close_menu = true;
                                }
                                ui.separator();
                                if context_menu_row(
                                    ui,
                                    "cm_fav",
                                    Icon::Heart { filled: is_fav },
                                    if is_fav { "Remove from Favorites" } else { "Add to Favorites" },
                                    false,
                                    pal,
                                )
                                .clicked()
                                {
                                    self.player.toggle_favorite(&track);
                                    close_menu = true;
                                }
                                if context_menu_row(ui, "cm_pl", Icon::ListPlus, "Add to playlist...", false, pal).clicked() {
                                    self.playlist_picker_track = Some(track.clone());
                                    close_menu = true;
                                }
                                if context_menu_row(
                                    ui,
                                    "cm_dl",
                                    if is_dl { Icon::Check } else { Icon::Download },
                                    if is_dl { "Remove download" } else { "Download offline" },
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
                                    close_menu = true;
                                }
                                ui.separator();
                                if context_menu_row(ui, "cm_art", Icon::User, &format!("Go to {}", track.artist), false, pal).clicked() {
                                    let a = track.artist.clone();
                                    self.expanded_player = false;
                                    self.open_artist(&a, ctx);
                                    close_menu = true;
                                }
                                if context_menu_row(ui, "cm_edit_meta", Icon::Edit, "Edit track info...", false, pal).clicked() {
                                    self.open_edit_track_modal(&track);
                                    close_menu = true;
                                }
                                if context_menu_row(ui, "cm_copy", Icon::Share, "Copy share link", false, pal).clicked() {
                                    ctx.copy_text(song_share_url(&track));
                                    self.show_toast("Copied song share link!", now_s);
                                    close_menu = true;
                                }
                                if let Some(ref pid) = playlist_id {
                                    if context_menu_row(ui, "cm_rm_pl", Icon::Trash, "Remove from playlist", true, pal).clicked() {
                                        self.player.remove_track_from_playlist(pid, &track.id);
                                        close_menu = true;
                                    }
                                }
                                if context_menu_row(ui, "cm_more", Icon::MoreVertical, "More options...", false, pal).clicked() {
                                    self.options_track = Some((track, playlist_id));
                                    close_menu = true;
                                }
                            }
                            ContextMenuTarget::SidebarPlaylist(pid) => {
                                if let Some(pl) = snap.playlists.iter().find(|p| p.id == pid).cloned() {
                                    let songs: Vec<Track> = pl.track_ids.iter().filter_map(|id| snap.track_store.get(id).cloned()).collect();
                                    ui.horizontal(|ui| {
                                        ui.add_space(6.0);
                                        ui.vertical(|ui| {
                                            ui.set_max_width(menu_w - 28.0);
                                            ui.add(egui::Label::new(RichText::new(&pl.name).strong().size(12.5).color(pal.text_primary)).truncate());
                                            ui.label(RichText::new(format!("{} songs", songs.len())).size(11.0).color(pal.text_secondary));
                                        });
                                    });
                                    ui.add_space(2.0);
                                    ui.separator();
                                    if context_menu_row(ui, "cm_pl_open", Icon::ListMusic, "Open playlist", false, pal).clicked() {
                                        self.open_playlist_collection(&pl.id);
                                        close_menu = true;
                                    }
                                    let is_pinned = snap.pinned_playlists.iter().any(|x| x == &pl.id);
                                    if context_menu_row(
                                        ui,
                                        "cm_pl_pin",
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
                                        close_menu = true;
                                    }
                                    if !songs.is_empty() && context_menu_row(ui, "cm_pl_play", Icon::Play, "Play", false, pal).clicked() {
                                        self.player.play_queue(songs.clone(), 0);
                                        close_menu = true;
                                    }
                                    if !songs.is_empty() && context_menu_row(ui, "cm_pl_shuf", Icon::Shuffle, "Shuffle", snap.is_shuffle && !snap.is_smart_shuffle, pal).clicked() {
                                        self.player.play_shuffled(songs.clone());
                                        close_menu = true;
                                    }
                                    if !songs.is_empty() && context_menu_row(ui, "cm_pl_smart_shuf", Icon::Shuffle, "✦ Smart Shuffle", snap.is_smart_shuffle, pal).clicked() {
                                        self.player.play_smart_shuffle(songs.clone());
                                        self.show_toast("Smart Shuffle on — adding suggested songs", now_s);
                                        close_menu = true;
                                    }
                                    if !songs.is_empty() && context_menu_row(ui, "cm_pl_q", Icon::ListPlus, "Add all to queue", false, pal).clicked() {
                                        let n = songs.len();
                                        self.player.append_tracks_to_queue(songs.clone());
                                        self.show_toast(format!("Added {n} songs to queue"), now_s);
                                        close_menu = true;
                                    }
                                    ui.separator();
                                    if context_menu_row(ui, "cm_pl_ren", Icon::Edit, "Rename playlist", false, pal).clicked() {
                                        self.open_playlist_collection(&pl.id);
                                        self.renaming_playlist_id = Some(pl.id.clone());
                                        self.rename_buf = pl.name.clone();
                                        close_menu = true;
                                    }
                                    if !songs.is_empty() && context_menu_row(ui, "cm_pl_dedupe", Icon::Refresh, "Remove duplicates", false, pal).clicked() {
                                        let removed = self.player.deduplicate_playlist(&pl.id);
                                        self.show_toast(
                                            if removed > 0 {
                                                format!("Removed {removed} duplicate {}.", if removed == 1 { "song" } else { "songs" })
                                            } else {
                                                "No duplicate songs found.".into()
                                            },
                                            now_s,
                                        );
                                        close_menu = true;
                                    }
                                    if context_menu_row(ui, "cm_pl_dup", Icon::Duplicate, "Duplicate playlist", false, pal).clicked() {
                                        self.player.duplicate_playlist(&pl.id);
                                        self.show_toast("Playlist duplicated.", now_s);
                                        close_menu = true;
                                    }
                                    if !songs.is_empty() && context_menu_row(ui, "cm_pl_share_url", Icon::Share, "Copy share link", false, pal).clicked() {
                                        ctx.copy_text(playlist_share_url(&pl.name, &songs));
                                        self.show_toast("Copied playlist share link!", now_s);
                                        close_menu = true;
                                    }
                                    if !songs.is_empty() && context_menu_row(ui, "cm_pl_share", Icon::Share, "Copy FRFPL1 share code", false, pal).clicked() {
                                        let code = encode_share_code(&pl.name, &songs);
                                        ctx.copy_text(share_message(&pl.name, songs.len(), &code));
                                        self.show_toast("Copied playlist share code!", now_s);
                                        close_menu = true;
                                    }
                                    if context_menu_row(ui, "cm_pl_more", Icon::MoreVertical, "More options...", false, pal).clicked() {
                                        self.extra.playlist_menu_id = Some(pl.id.clone());
                                        close_menu = true;
                                    }
                                    ui.separator();
                                    if context_menu_row(ui, "cm_pl_del", Icon::Trash, "Delete playlist", true, pal).clicked() {
                                        self.player.delete_playlist(&pl.id);
                                        self.close_if_deleted_playlist(&pl.id);
                                        close_menu = true;
                                    }
                                } else {
                                    close_menu = true;
                                }
                            }
                            ContextMenuTarget::QueueItem { idx, track } => {
                                let is_fav = snap.favorites.iter().any(|id| id == &track.id);
                                ui.horizontal(|ui| {
                                    ui.add_space(6.0);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(menu_w - 28.0);
                                        ui.add(egui::Label::new(RichText::new(&track.title).strong().size(12.5).color(pal.text_primary)).truncate());
                                        ui.add(egui::Label::new(RichText::new(&track.artist).size(11.0).color(pal.text_secondary)).truncate());
                                    });
                                });
                                ui.add_space(2.0);
                                ui.separator();
                                if context_menu_row(ui, "cm_q_play", Icon::Play, "Play now", false, pal).clicked() {
                                    self.player.play_queue_index(idx);
                                    close_menu = true;
                                }
                                if idx > 0 && context_menu_row(ui, "cm_q_up", Icon::ArrowUp, "Move up", false, pal).clicked() {
                                    self.player.move_queue_track(idx, idx - 1);
                                    close_menu = true;
                                }
                                if idx + 1 < snap.queue.len() && context_menu_row(ui, "cm_q_dn", Icon::ArrowDown, "Move down", false, pal).clicked() {
                                    self.player.move_queue_track(idx, idx + 1);
                                    close_menu = true;
                                }
                                ui.separator();
                                if context_menu_row(
                                    ui,
                                    "cm_q_fav",
                                    Icon::Heart { filled: is_fav },
                                    if is_fav { "Remove from Favorites" } else { "Add to Favorites" },
                                    false,
                                    pal,
                                )
                                .clicked()
                                {
                                    self.player.toggle_favorite(&track);
                                    close_menu = true;
                                }
                                if context_menu_row(ui, "cm_q_pl", Icon::ListPlus, "Add to playlist...", false, pal).clicked() {
                                    self.playlist_picker_track = Some(track.clone());
                                    close_menu = true;
                                }
                                if context_menu_row(ui, "cm_q_art", Icon::User, &format!("Go to {}", track.artist), false, pal).clicked() {
                                    let a = track.artist.clone();
                                    self.expanded_player = false;
                                    self.open_artist(&a, ctx);
                                    close_menu = true;
                                }
                                ui.separator();
                                if context_menu_row(ui, "cm_q_rm", Icon::Trash, "Remove from queue", true, pal).clicked() {
                                    self.player.remove_from_queue(idx);
                                    close_menu = true;
                                }
                            }
                        }
                    });
            });

        if !close_menu && ctx.cumulative_frame_nr() > opened_frame {
            let clicked_outside = ctx.input(|i| {
                let any_press = i.pointer.primary_pressed() || i.pointer.secondary_pressed();
                if !any_press {
                    return false;
                }
                i.pointer
                    .interact_pos()
                    .map(|p| !area_resp.response.rect.contains(p))
                    .unwrap_or(true)
            });
            if clicked_outside {
                close_menu = true;
            }
        }
        if close_menu {
            self.context_menu = None;
        }
    }
}

impl FrfNativeApp {
    fn draw_sidebar_full(&mut self, ui: &mut Ui, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette) {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            if let Some(ref tex) = self.logo_tex {
                let (lr, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                paint_themed_logo(ui, lr, tex, pal);
                ui.add_space(8.0);
            }
            ui.label(RichText::new("FRF Music").strong().size(22.0).color(pal.text_primary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(
                    ui,
                    "collapse_sidebar",
                    Icon::PanelLeftClose,
                    30.0,
                    16.0,
                    pal.text_secondary,
                    pal.card,
                )
                .on_hover_text("Hide sidebar")
                .clicked()
                {
                    self.sidebar_open = false;
                }
            });
        });

        let lang_sb = snap.settings.language.as_str();
        if self.player.offline_only() {
            let is_auto = self.player.is_auto_offline() && !self.player.manual_offline_only();
            ui.add_space(6.0);
            let (off_r, off_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
            let off_col = if is_auto {
                Color32::from_rgb(249, 115, 22)
            } else {
                Color32::from_rgb(251, 191, 36)
            };
            ui.painter().rect_filled(
                off_r,
                CornerRadius::same(99),
                with_alpha(off_col, if off_resp.hovered() { 48 } else { 28 }),
            );
            ui.painter().rect_stroke(
                off_r,
                CornerRadius::same(99),
                Stroke::new(1.0_f32, with_alpha(off_col, 165)),
                egui::StrokeKind::Inside,
            );
            icons::paint(ui.painter(), Icon::Plane, Pos2::new(off_r.left() + 16.0, off_r.center().y), 13.0, off_col);
            ui.painter().text(
                Pos2::new(off_r.left() + 30.0, off_r.center().y),
                egui::Align2::LEFT_CENTER,
                if is_auto {
                    "NO INTERNET"
                } else {
                    i18n::tr(lang_sb, "OFFLINE")
                },
                egui::FontId::proportional(11.5),
                off_col,
            );
            ui.painter().text(
                Pos2::new(off_r.right() - 10.0, off_r.center().y),
                egui::Align2::RIGHT_CENTER,
                if is_auto { "↻" } else { "×" },
                egui::FontId::proportional(12.5),
                with_alpha(off_col, 200),
            );
            if off_resp
                .on_hover_text(if is_auto {
                    "No internet detected — click to retry connection"
                } else {
                    "Offline Mode active — click to go back online"
                })
                .clicked()
            {
                if is_auto {
                    self.player.recheck_network_now();
                    self.show_toast("Checking internet connection...", ctx.input(|i| i.time));
                } else {
                    self.player.set_offline_only(false);
                    self.show_toast("Offline Mode disabled — streaming restored.", ctx.input(|i| i.time));
                }
            }
        }

        ui.add_space(12.0);
        let lang = snap.settings.language.as_str();
        for &(sec, ico, label) in &[
            (NavSection::Home, Icon::Home, "Home"),
            (NavSection::Search, Icon::Search, "Search"),
            (NavSection::Library, Icon::Library, "Library"),
            (NavSection::Profile, Icon::User, "Profile"),
            (NavSection::Settings, Icon::Settings, "Settings"),
        ] {
            let active = self.nav == sec && self.collection.is_none() && self.active_artist.is_none();
            if sidebar_nav_btn(ui, ("nav", label), ico, i18n::tr(lang, label), active, pal).clicked() {
                self.nav = sec;
                self.collection = None;
                self.active_artist = None;
                self.settings_section = None;
                self.expanded_player = false;
            }
        }

        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(i18n::tr(lang, "YOUR PLAYLISTS")).size(11.0).strong().color(pal.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "new_pl_sidebar", Icon::Plus, 24.0, 14.0, pal.text_secondary, pal.card)
                    .on_hover_text("New playlist")
                    .clicked()
                {
                    self.creating_playlist = !self.creating_playlist;
                }
            });
        });

        if self.creating_playlist {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.new_playlist_name)
                        .hint_text("Playlist name")
                        .desired_width((ui.available_width() - 48.0).max(80.0)),
                );
                if (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || icon_btn(ui, "confirm_new_pl", Icon::Check, 26.0, 14.0, pal.highlight, pal.card).clicked()
                {
                    let name = self.new_playlist_name.trim().to_string();
                    if !name.is_empty() {
                        self.player.create_playlist(&name);
                    }
                    self.new_playlist_name.clear();
                    self.creating_playlist = false;
                }
            });
        }

        ui.add_space(6.0);
        let active_dls = self.player.active_downloads();
        let footer_reserve = if active_dls.is_empty() { 28.0 } else { 76.0 };
        let scroll_h = (ui.available_height() - footer_reserve).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("sidebar_playlists")
            .max_height(scroll_h)
            .show(ui, |ui| {
                let fav_active = matches!(self.collection, Some(CollectionKind::Favorites));
                if sidebar_playlist_btn(
                    ui,
                    ("sb_pl", "favorites"),
                    Icon::Heart { filled: fav_active },
                    None,
                    i18n::tr(lang, "Favorites"),
                    snap.favorites.len(),
                    fav_active,
                    pal,
                )
                .clicked()
                {
                    self.collection = Some(CollectionKind::Favorites);
                    self.active_artist = None;
                }

                let mut sb_pls = snap.playlists.clone();
                sb_pls.sort_by_key(|p| {
                    snap.pinned_playlists
                        .iter()
                        .position(|x| x == &p.id)
                        .unwrap_or(usize::MAX)
                });
                for pl in &sb_pls {
                    let active = matches!(&self.collection, Some(CollectionKind::Playlist(pid)) if pid == &pl.id);
                    let is_pinned = snap.pinned_playlists.iter().any(|x| x == &pl.id);
                    let cover = pl
                        .cover_url
                        .as_deref()
                        .or_else(|| {
                            pl.track_ids
                                .first()
                                .and_then(|tid| snap.track_store.get(tid))
                                .and_then(|t| t.cover_url.as_deref())
                        })
                        .and_then(|u| self.covers.get(ctx, u))
                        .map(|(t, _)| t);

                    let disp_name = if is_pinned {
                        format!("★ {}", pl.name)
                    } else {
                        pl.name.clone()
                    };
                    let sb_resp = sidebar_playlist_btn(
                        ui,
                        ("sb_pl", &pl.id),
                        Icon::ListMusic,
                        cover.as_ref(),
                        &disp_name,
                        pl.track_ids.len(),
                        active,
                        pal,
                    );
                    if sb_resp.clicked() {
                        self.open_playlist_collection(&pl.id);
                    }
                    if sb_resp.secondary_clicked() {
                        self.open_context_menu(ctx, sb_resp.rect.center(), ContextMenuTarget::SidebarPlaylist(pl.id.clone()));
                    }
                }
            });

        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Streams via YouTube Music & Invidious")
                        .size(11.0)
                        .color(pal.text_secondary),
                );
            });
            if !active_dls.is_empty() {
                ui.add_space(6.0);
                let total_b: u64 = active_dls.iter().map(|d| d.total).sum();
                let done_b: u64 = active_dls.iter().map(|d| d.bytes).sum();
                let frac = if total_b > 0 {
                    (done_b as f32 / total_b as f32).clamp(0.04, 1.0)
                } else {
                    0.18
                };
                let pct = (frac * 100.0).round() as u32;
                let (dl_r, dl_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
                ui.painter().rect_filled(dl_r, CornerRadius::same(10), if dl_resp.hovered() { with_alpha(pal.highlight, 30) } else { pal.card });
                ui.painter().rect_stroke(dl_r, CornerRadius::same(10), Stroke::new(1.0_f32, with_alpha(pal.highlight, 110)), egui::StrokeKind::Inside);
                let lbl = format!("Downloading ({}) · {pct}%", active_dls.len());
                ui.painter().text(
                    Pos2::new(dl_r.left() + 10.0, dl_r.top() + 14.0),
                    egui::Align2::LEFT_CENTER,
                    lbl,
                    egui::FontId::proportional(11.5),
                    pal.text_primary,
                );
                let bar_bg = Rect::from_min_max(
                    Pos2::new(dl_r.left() + 10.0, dl_r.bottom() - 12.0),
                    Pos2::new(dl_r.right() - 10.0, dl_r.bottom() - 7.0),
                );
                ui.painter().rect_filled(bar_bg, CornerRadius::same(3), pal.surface);
                ui.painter().rect_filled(
                    Rect::from_min_size(bar_bg.left_top(), Vec2::new(bar_bg.width() * frac, bar_bg.height())),
                    CornerRadius::same(3),
                    pal.highlight,
                );
                if dl_resp.on_hover_text("Click to view Downloads").clicked() {
                    self.collection = Some(CollectionKind::Downloads);
                    self.active_artist = None;
                }
            }
        });
    }

    fn draw_sidebar_slim(&mut self, ui: &mut Ui, pal: &ThemePalette) {
        ui.vertical_centered(|ui| {
            if icon_btn(ui, "expand_sidebar", Icon::PanelLeftOpen, 38.0, 18.0, pal.text_secondary, pal.card)
                .on_hover_text("Show sidebar")
                .clicked()
            {
                self.sidebar_open = true;
            }
            ui.add_space(8.0);
            for (sec, ico, tip) in [
                (NavSection::Home, Icon::Home, "Home"),
                (NavSection::Search, Icon::Search, "Search"),
                (NavSection::Library, Icon::Library, "Library"),
                (NavSection::Profile, Icon::User, "Profile"),
                (NavSection::Settings, Icon::Settings, "Settings"),
            ] {
                let active = self.nav == sec && self.collection.is_none() && self.active_artist.is_none();
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                let resp = ui.interact(rect, Id::new(("slim", tip)), Sense::click());
                if active {
                    ui.painter().rect_filled(rect, CornerRadius::same(8), pal.card);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(8), with_alpha(pal.card, 160));
                }
                let col = if active { pal.highlight } else if resp.hovered() { pal.text_primary } else { pal.text_secondary };
                icons::paint(ui.painter(), ico, rect.center(), 18.0, col);
                if resp.on_hover_text(tip).clicked() {
                    self.nav = sec;
                    self.collection = None;
                    self.active_artist = None;
                }
                ui.add_space(2.0);
            }
        });
    }

    fn draw_center(&mut self, ui: &mut Ui, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette, now_s: f32) {
        let offline_only = self.player.offline_only();
        if offline_only {
            let lang = snap.settings.language.as_str();
            ui.horizontal(|ui| {
                let is_auto = self.player.is_auto_offline() && !self.player.manual_offline_only();
                let off_col = if is_auto {
                    Color32::from_rgb(249, 115, 22)
                } else {
                    Color32::from_rgb(251, 191, 36)
                };
                let lbl = if is_auto {
                    "⚠ NO INTERNET".to_string()
                } else {
                    format!("✈ {}", i18n::tr(lang, "OFFLINE"))
                };
                let chip_btn = egui::Button::new(RichText::new(lbl).size(11.5).strong().color(off_col))
                    .fill(with_alpha(off_col, 26))
                    .stroke(Stroke::new(1.0_f32, with_alpha(off_col, 155)))
                    .corner_radius(CornerRadius::same(99));
                if ui
                    .add(chip_btn)
                    .on_hover_text(if is_auto {
                        "No internet detected — playing buffered & downloaded songs (click to retry)"
                    } else {
                        "Offline Mode active — click to turn off"
                    })
                    .clicked()
                {
                    if is_auto {
                        self.player.recheck_network_now();
                        self.show_toast("Checking internet connection...", now_s as f64);
                    } else {
                        self.player.set_offline_only(false);
                        self.show_toast("Offline Mode disabled — streaming restored.", now_s as f64);
                    }
                }
            });
            ui.add_space(6.0);
        }

        let cur_view_hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::mem::discriminant(&self.nav).hash(&mut h);
            self.active_artist.hash(&mut h);
            match &self.collection {
                None => 0u8.hash(&mut h),
                Some(CollectionKind::Favorites) => 1u8.hash(&mut h),
                Some(CollectionKind::Downloads) => 2u8.hash(&mut h),
                Some(CollectionKind::Recent) => 3u8.hash(&mut h),
                Some(CollectionKind::Playlist(pid)) => {
                    4u8.hash(&mut h);
                    pid.hash(&mut h);
                }
                Some(CollectionKind::Album(a)) => {
                    5u8.hash(&mut h);
                    a.hash(&mut h);
                }
                Some(CollectionKind::ArtistLocal(a)) => {
                    6u8.hash(&mut h);
                    a.hash(&mut h);
                }
                Some(CollectionKind::Remote { browse_id, .. }) => {
                    7u8.hash(&mut h);
                    browse_id.hash(&mut h);
                }
                Some(CollectionKind::Mix { title, .. }) => {
                    8u8.hash(&mut h);
                    title.hash(&mut h);
                }
            }
            self.settings_section.as_ref().map(std::mem::discriminant).hash(&mut h);
            std::mem::discriminant(&self.lib_tab).hash(&mut h);
            h.finish()
        };
        if self.last_view_hash != cur_view_hash {
            self.last_view_hash = cur_view_hash;
            self.view_changed_at = now_s as f64;
        }
        if !snap.settings.reduced_motion {
            let elapsed = (now_s as f64 - self.view_changed_at).max(0.0) as f32;
            let dur = 0.22_f32;
            if elapsed < dur {
                let p = (elapsed / dur).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - p).powi(3);
                ui.add_space((1.0 - ease) * 12.0);
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }

        if let Some(artist) = self.active_artist.clone() {
            self.draw_artist_detail(ui, ctx, snap, pal, now_s, &artist);
            return;
        }
        if let Some(kind) = self.collection.clone() {
            self.draw_collection_view(ui, ctx, snap, pal, now_s, &kind);
            return;
        }

        match self.nav {
            NavSection::Home => self.draw_home(ui, ctx, snap, pal, now_s),
            NavSection::Search => self.draw_search(ui, ctx, snap, pal, now_s),
            NavSection::Library => self.draw_library(ui, ctx, snap, pal, now_s),
            NavSection::Profile => self.draw_profile(ui, ctx, snap, pal, now_s),
            NavSection::Settings => self.draw_settings(ui, snap, pal),
        }
    }

    fn draw_home(&mut self, ui: &mut Ui, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette, now_s: f32) {
        let offline_only = self.player.offline_only();
        let api_picks = self.home_picks.lock().unwrap().clone();
        let mut quick_picks: Vec<Track> = if offline_only {
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for t in snap
                .recently_played
                .iter()
                .chain(snap.downloads.iter().filter_map(|id| snap.track_store.get(id)))
                .chain(snap.tracks.iter())
            {
                if self.player.is_song_available_offline(t) && seen.insert(t.id.clone()) {
                    out.push(t.clone());
                }
            }
            out
        } else if !api_picks.is_empty() {
            api_picks
        } else if !snap.recently_played.is_empty() {
            snap.recently_played.clone()
        } else {
            snap.tracks.clone()
        };
        if offline_only {
            quick_picks.retain(|t| self.player.is_song_available_offline(t));
        }

        let mut trigger_load_more = false;
        let compact_cards = snap.settings.compact_view || snap.settings.icon_size == "compact";
        let large_cards = snap.settings.icon_size == "large";
        let (card_sz, card_gap) = home_card_dims(compact_cards, large_cards);
        let section_gap = 24.0;
        let home_scroll_out = egui::ScrollArea::vertical().id_salt("home_main_scroll").show(ui, |ui| {
            // Balanced greeting banner with avatar, library summary, and instant Resume pill
            let lang = snap.settings.language.as_str();
            let hr = crate::native_player::local_hour_now();
            let greet = match hr {
                5..=11 => i18n::tr(lang, "Good morning"),
                12..=17 => i18n::tr(lang, "Good afternoon"),
                18..=22 => i18n::tr(lang, "Good evening"),
                _ => "Late night listening",
            };
            egui::Frame::NONE
                .fill(with_alpha(pal.surface, 175))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(16))
                .inner_margin(egui::Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (prof_rect, prof_resp) = ui.allocate_exact_size(Vec2::new(340.0, 48.0), Sense::click());
                        let av_r = Rect::from_min_size(prof_rect.left_top() + Vec2::new(0.0, 2.0), Vec2::splat(44.0));
                        let av_tex = snap
                            .settings
                            .profile_avatar
                            .as_deref()
                            .and_then(|u| self.covers.get(ctx, u))
                            .map(|(t, _)| t);
                        if let Some(tex) = av_tex {
                            paint_rounded_cover(ui.painter(), av_r, 22.0, Some(&tex), pal.card, pal.text_secondary);
                        } else {
                            ui.painter().circle_filled(av_r.center(), 22.0, pal.card);
                            let initial = snap.settings.profile_name.chars().next().unwrap_or('M').to_ascii_uppercase().to_string();
                            ui.painter().text(av_r.center(), egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(17.0), pal.text_primary);
                        }
                        ui.painter().circle_stroke(av_r.center(), 22.0, Stroke::new(1.0_f32, if prof_resp.hovered() { pal.highlight } else { pal.border }));
                        ui.painter().text(
                            Pos2::new(av_r.right() + 12.0, prof_rect.top() + 15.0),
                            egui::Align2::LEFT_CENTER,
                            format!("{greet}, {}", snap.settings.profile_name),
                            egui::FontId::proportional(17.5),
                            pal.text_primary,
                        );
                        let sub_summary = if snap.tracks.is_empty() && snap.playlists.is_empty() {
                            "View your profile".to_string()
                        } else if snap.downloads.is_empty() {
                            format!("{} songs · {} playlists", snap.tracks.len(), snap.playlists.len())
                        } else {
                            format!(
                                "{} songs · {} playlists · {} offline",
                                snap.tracks.len(),
                                snap.playlists.len(),
                                snap.downloads.len()
                            )
                        };
                        ui.painter().text(
                            Pos2::new(av_r.right() + 12.0, prof_rect.top() + 34.0),
                            egui::Align2::LEFT_CENTER,
                            sub_summary,
                            egui::FontId::proportional(12.0),
                            pal.text_secondary,
                        );
                        if prof_resp.on_hover_text("Open your profile").clicked() {
                            self.nav = NavSection::Profile;
                        }
                        if !snap.is_playing {
                            if let Some(ref ct) = snap.current_track {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let short_t: String = ct.title.chars().take(24).collect();
                                    let lbl = if ct.title.chars().count() > 24 {
                                        format!("▶ Resume: {short_t}...")
                                    } else {
                                        format!("▶ Resume: {short_t}")
                                    };
                                    if pill_btn(ui, &lbl, true, pal)
                                        .on_hover_text(format!("Resume {} by {}", ct.title, ct.artist))
                                        .clicked()
                                    {
                                        self.player.toggle_play();
                                    }
                                });
                            }
                        }
                    });
                });

            ui.add_space(section_gap - 4.0);
            let pages_count = quick_picks.len().div_ceil(8).max(1);
            if self.quick_picks_page >= pages_count {
                self.quick_picks_page = 0;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(i18n::tr(lang, "Quick Picks")).strong().size(22.0).color(pal.text_primary));
                if pages_count > 1 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_btn(ui, "qp_next", Icon::ChevronRight, 28.0, 14.0, pal.text_primary, pal.card).clicked() {
                            self.quick_picks_page = (self.quick_picks_page + 1) % pages_count;
                        }
                        ui.label(
                            RichText::new(format!("{} / {}", self.quick_picks_page + 1, pages_count))
                                .size(11.5)
                                .color(pal.text_secondary),
                        );
                        if icon_btn(ui, "qp_prev", Icon::ChevronLeft, 28.0, 14.0, pal.text_primary, pal.card).clicked() {
                            self.quick_picks_page = (self.quick_picks_page + pages_count - 1) % pages_count;
                        }
                    });
                }
            });
            ui.add_space(10.0);

            if quick_picks.is_empty() {
                if offline_only {
                    egui::Frame::NONE
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(14.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("No offline songs available yet. Download songs or import local audio files.")
                                        .size(13.0)
                                        .color(pal.text_secondary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if pill_btn(ui, "Go Online", true, pal).clicked() {
                                        self.player.set_offline_only(false);
                                    }
                                });
                            });
                        });
                } else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Loading songs...").size(13.5).color(pal.text_secondary));
                    });
                }
            } else {
                let start = self.quick_picks_page * 8;
                let page_slice: Vec<Track> = quick_picks.iter().skip(start).take(8).cloned().collect();
                let qp_gap = 12.0;
                let avail_w = ui.available_width().max(380.0);
                let col_w = ((avail_w - qp_gap) * 0.5).max(180.0);
                for (r_idx, pair) in page_slice.chunks(2).enumerate() {
                    let base_idx = start + r_idx * 2;
                    ui.horizontal(|ui| {
                        for (offset, t) in pair.iter().enumerate() {
                            self.draw_quick_pick_tile(ui, ctx, snap, pal, now_s, t, &quick_picks, base_idx + offset, col_w);
                            if offset == 0 {
                                ui.add_space(qp_gap);
                            }
                        }
                    });
                    if r_idx + 1 < page_slice.chunks(2).len() {
                        ui.add_space(8.0);
                    }
                }
            }

            // Prepare feed snapshot early so "Your Artists" can surface real artists right away.
            let feed_snap = if offline_only {
                Vec::new()
            } else {
                self.home_feed.lock().unwrap().clone()
            };

            // Artists shelf: ALWAYS populated from followed → most played → recently played → quick picks/feed
            // so the home screen stays balanced even when no artists are manually followed.
            let mut home_artists = build_home_artists(snap, &quick_picks, &feed_snap, &self.recent_search_items);
            let photo_cache_snap = self.home_artist_photos.lock().unwrap().clone();
            let mut to_hydrate: Vec<String> = Vec::new();
            for item in &mut home_artists {
                let key = item.name.to_ascii_lowercase();
                if let Some((cached_photo, cached_bid)) = photo_cache_snap.get(&key) {
                    if cached_photo.is_some() {
                        item.photo_url = cached_photo.clone();
                    }
                    if item.browse_id.is_none() && cached_bid.is_some() {
                        item.browse_id = cached_bid.clone();
                    }
                } else if !offline_only
                    && !self.home_artist_photos_requested.contains(&key)
                    && to_hydrate.len() < 8
                {
                    self.home_artist_photos_requested.insert(key);
                    to_hydrate.push(item.name.clone());
                }
            }
            if !to_hydrate.is_empty() {
                let p = self.player.clone();
                let cache_arc = self.home_artist_photos.clone();
                let egui_ctx = ctx.clone();
                self.player.runtime.spawn(async move {
                    let mut updates: Vec<(String, Option<String>, Option<String>)> = Vec::new();
                    for name in to_hydrate {
                        let (list, _) = p.youtube.search_artists_page(&name, None).await;
                        let target_low = name.to_ascii_lowercase();
                        let matched = list.into_iter().find(|a| {
                            let an = a.name.to_ascii_lowercase();
                            an == target_low || an.contains(&target_low) || target_low.contains(&an)
                        });
                        if let Some(a) = matched {
                            let photo = (!a.thumbnail.is_empty()).then_some(a.thumbnail);
                            let bid = (!a.id.is_empty()).then_some(a.id);
                            updates.push((target_low, photo, bid));
                        } else {
                            updates.push((target_low, None, None));
                        }
                    }
                    if !updates.is_empty() {
                        let mut g = cache_arc.lock().unwrap();
                        for (k, photo, bid) in updates {
                            g.insert(k, (photo, bid));
                        }
                        egui_ctx.request_repaint();
                    }
                });
            }

            if !home_artists.is_empty() {
                ui.add_space(section_gap);
                let art_sec_title = if !snap.followed_artists.is_empty() {
                    "Your Artists"
                } else {
                    "Artists for you"
                };
                let mut art_off = *self.home_strip_scroll.get("home_artists").unwrap_or(&0.0);
                let (d_off, _) = draw_home_shelf_header(
                    ui,
                    "home_artists",
                    "",
                    art_sec_title,
                    home_artists.len() > 4,
                    None,
                    pal,
                );
                art_off = (art_off + d_off).max(0.0);
                ui.add_space(10.0);
                let art_card_w = (card_sz - 12.0).max(114.0);
                let art_d = (art_card_w - 22.0).max(88.0);
                let mut open_home_artist: Option<(String, Option<String>)> = None;
                let art_out = egui::ScrollArea::horizontal()
                    .id_salt("home_artists_strip")
                    .horizontal_scroll_offset(art_off)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (ai, item) in home_artists.iter().enumerate() {
                                ui.push_id(("home_art_it", ai, &item.name), |ui| {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(art_card_w, art_d + 46.0),
                                        Layout::top_down(Align::Center),
                                        |ui| {
                                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(art_d), Sense::click());
                                            let tex = if ui.is_rect_visible(r.expand(200.0)) {
                                                item.photo_url
                                                    .as_deref()
                                                    .and_then(|u| self.covers.get(ctx, u))
                                                    .map(|(h, _)| h)
                                            } else {
                                                None
                                            };
                                            if let Some(ref img) = tex {
                                                paint_rounded_cover(ui.painter(), r, art_d * 0.5, Some(img), pal.card, pal.text_secondary);
                                            } else {
                                                ui.painter().circle_filled(r.center(), art_d * 0.5, pal.card);
                                                let initial = item.name.chars().next().unwrap_or('A').to_ascii_uppercase().to_string();
                                                ui.painter().text(
                                                    r.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    initial,
                                                    egui::FontId::proportional((art_d * 0.34).round()),
                                                    pal.highlight,
                                                );
                                            }
                                            let stroke_col = if resp.hovered() {
                                                pal.highlight
                                            } else {
                                                with_alpha(pal.border, 170)
                                            };
                                            ui.painter().circle_stroke(
                                                r.center(),
                                                art_d * 0.5,
                                                Stroke::new(if resp.hovered() { 2.0_f32 } else { 1.0_f32 }, stroke_col),
                                            );
                                            ui.add_space(7.0);
                                            ui.set_max_width(art_card_w - 4.0);
                                            ui.add(egui::Label::new(RichText::new(&item.name).strong().size(13.0).color(pal.text_primary)).truncate());
                                            ui.add(egui::Label::new(RichText::new(&item.subtitle).size(11.5).color(pal.text_secondary)).truncate());
                                            if resp.clicked() {
                                                open_home_artist = Some((item.name.clone(), item.browse_id.clone()));
                                            }
                                        },
                                    );
                                });
                                ui.add_space(card_gap);
                            }
                        });
                    });
                self.home_strip_scroll.insert("home_artists".into(), art_out.state.offset.x);
                if let Some((aname, bid)) = open_home_artist {
                    self.open_artist_with_id(&aname, bid, ctx);
                    return;
                }
            }

            // "Jump Back In" horizontal shelf of recently opened playlists & albums
            let recent_colls = self.player.recent_collections();
            let visible_colls: Vec<RecentCollectionEntry> = if offline_only {
                recent_colls
                    .into_iter()
                    .filter(|c| c.kind != "remote")
                    .collect()
            } else {
                recent_colls
            };
            if !visible_colls.is_empty() {
                ui.add_space(section_gap);
                let mut jbi_off = *self.home_strip_scroll.get("home_jbi_colls").unwrap_or(&0.0);
                let (d_off, hist_clicked) = draw_home_shelf_header(
                    ui,
                    "home_jbi_colls",
                    "",
                    i18n::tr(lang, "Jump Back In"),
                    visible_colls.len() > 3,
                    Some(i18n::tr(lang, "History")),
                    pal,
                );
                if hist_clicked {
                    self.open_history_tab();
                }
                jbi_off = (jbi_off + d_off).max(0.0);
                ui.add_space(10.0);
                let mut open_recent: Option<RecentCollectionEntry> = None;
                let jbi_out = egui::ScrollArea::horizontal()
                    .id_salt("home_jump_back_in_colls")
                    .horizontal_scroll_offset(jbi_off)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (ci, entry) in visible_colls.iter().enumerate() {
                                ui.push_id(("home_jbi_c", ci, &entry.id), |ui| {
                                    ui.allocate_ui_with_layout(Vec2::new(card_sz, card_sz + 48.0), Layout::top_down(Align::LEFT), |ui| {
                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(card_sz), Sense::click());
                                        let tex = if ui.is_rect_visible(r.expand(220.0)) {
                                            entry
                                                .thumbnail
                                                .as_deref()
                                                .and_then(|u| self.covers.get(ctx, u))
                                                .map(|(h, _)| h)
                                        } else {
                                            None
                                        };
                                        if let Some(ref t_art) = tex {
                                            paint_rounded_cover(ui.painter(), r, 12.0, Some(t_art), pal.card, pal.text_secondary);
                                        } else {
                                            ui.painter().rect_filled(r, CornerRadius::same(12), pal.card);
                                            let ico = match entry.kind.as_str() {
                                                "album" => Icon::Disc,
                                                "favorites" => Icon::Heart { filled: true },
                                                "downloads" => Icon::Download,
                                                _ => Icon::ListMusic,
                                            };
                                            icons::paint(ui.painter(), ico, r.center(), 40.0, pal.highlight);
                                        }
                                        let kind_lbl = match entry.kind.as_str() {
                                            "album" => "ALBUM",
                                            "playlist" => "PLAYLIST",
                                            "remote" => "ONLINE",
                                            _ => "MIX",
                                        };
                                        let kb = Rect::from_min_size(r.left_top() + Vec2::splat(8.0), Vec2::new(60.0, 18.0));
                                        ui.painter().rect_filled(kb, CornerRadius::same(9), Color32::from_black_alpha(185));
                                        ui.painter().text(
                                            kb.center(),
                                            egui::Align2::CENTER_CENTER,
                                            kind_lbl,
                                            egui::FontId::proportional(9.5),
                                            pal.on_dark(),
                                        );
                                        if resp.hovered() {
                                            ui.painter().rect_stroke(
                                                r,
                                                CornerRadius::same(12),
                                                Stroke::new(1.5_f32, with_alpha(pal.highlight, 185)),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        ui.add_space(6.0);
                                        ui.set_max_width(card_sz);
                                        ui.add(egui::Label::new(RichText::new(&entry.title).strong().size(13.5).color(pal.text_primary)).truncate());
                                        ui.add(egui::Label::new(RichText::new(&entry.subtitle).size(12.0).color(pal.text_secondary)).truncate());
                                        if resp.clicked() {
                                            open_recent = Some(entry.clone());
                                        }
                                    });
                                });
                                ui.add_space(card_gap);
                            }
                        });
                    });
                self.home_strip_scroll.insert("home_jbi_colls".into(), jbi_out.state.offset.x);
                if let Some(rc) = open_recent {
                    self.open_recent_collection(&rc, snap, ctx);
                    return;
                }
            }

            // Made for you (Artist-grouped Daily Mixes 1-3 + Discover Mix + Rediscover Mix powered by daily artist radios)
            let mut mix_pool: Vec<Track> = if !snap.recently_played.is_empty() {
                snap.recently_played.clone()
            } else {
                quick_picks.clone()
            };
            if offline_only {
                mix_pool.retain(|t| self.player.is_song_available_offline(t));
            }
            if mix_pool.len() >= 4 {
                ui.add_space(section_gap);
                let mut mix_off = *self.home_strip_scroll.get("home_mixes").unwrap_or(&0.0);
                let (d_off, _) = draw_home_shelf_header(
                    ui,
                    "home_mixes",
                    "",
                    i18n::tr(lang, "Made for you"),
                    true,
                    None,
                    pal,
                );
                mix_off = (mix_off + d_off).max(0.0);
                ui.add_space(10.0);

                let mut artist_buckets: BTreeMap<String, Vec<Track>> = BTreeMap::new();
                for t in &mix_pool {
                    let a = t.artist.trim();
                    if !a.is_empty() && a != "YouTube Artist" && a != "Unknown Artist" {
                        artist_buckets.entry(a.to_string()).or_default().push(t.clone());
                    }
                }
                let mut sorted_artists: Vec<(String, Vec<Track>)> = artist_buckets.into_iter().collect();
                sorted_artists.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

                // Lazily fetch today's Daily Mix extras (top hits + similar radio) for top 3 lead artists
                let top_leads: Vec<(String, Option<String>)> = sorted_artists
                    .iter()
                    .take(3)
                    .map(|(a, trks)| (a.clone(), trks.iter().find_map(|t| t.youtube_id.clone())))
                    .collect();
                let seed_key: String = top_leads.iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>().join("|");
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
                                let merged_snapshot = {
                                    let mut g = arc_map.lock().unwrap();
                                    for (art, list) in fetched {
                                        g.insert(art, list);
                                    }
                                    g.clone()
                                };
                                p.save_cached_mix_extras(&merged_snapshot);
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
                    // Subtitle shows co-artists featured in the mix (matching HomeView.tsx)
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
                    mixes.push(("Daily Mix 1".into(), "Your recent rotation".into(), mix_pool.iter().take(16).cloned().collect()));
                }

                // Discover Mix: fresh tracks from different artists pulled from artist radios + quick picks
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
                    mixes.push(("Discover Mix".into(), "Fresh songs & similar artists".into(), discover_trks));
                }

                let fav_tracks: Vec<Track> = snap.favorites.iter().filter_map(|id| snap.track_store.get(id).cloned()).collect();
                if fav_tracks.len() >= 4 {
                    mixes.push(("Rediscover Mix".into(), "Favorites on repeat".into(), fav_tracks.into_iter().take(20).collect()));
                }

                let out = egui::ScrollArea::horizontal()
                    .id_salt("home_mixes_scroll")
                    .horizontal_scroll_offset(mix_off)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (m_title, m_sub, m_tracks) in &mixes {
                                self.draw_mix_collage_card(ui, ctx, pal, m_title, m_sub, m_tracks, card_sz);
                                ui.add_space(card_gap);
                            }
                        });
                    });
                self.home_strip_scroll.insert("home_mixes".into(), out.state.offset.x);
            }

            // More like [Current/Recent Artist]
            if !offline_only {
                let more_like_opt = self.more_like.lock().unwrap().clone();
                if let Some((_, m_artist, m_tracks)) = more_like_opt {
                    if !m_tracks.is_empty() {
                        let header = format!("More like {m_artist}");
                        ui.add_space(section_gap);
                        self.draw_shelf_section(ui, ctx, snap, pal, now_s, "more_like", "", &header, &m_tracks);
                    }
                }
            }

            // Your favorites / Your offline mixes / Recently Played / Most Played
            let fav_list: Vec<Track> = snap
                .favorites
                .iter()
                .filter_map(|id| snap.track_store.get(id).cloned())
                .filter(|t| !offline_only || self.player.is_song_available_offline(t))
                .take(12)
                .collect();
            if !fav_list.is_empty() {
                ui.add_space(section_gap);
                self.draw_shelf_section(ui, ctx, snap, pal, now_s, "home_favs", "", i18n::tr(lang, "Your favorites"), &fav_list);
            }
            let dl_list: Vec<Track> = snap
                .downloads
                .iter()
                .filter_map(|id| snap.track_store.get(id).cloned())
                .filter(|t| !offline_only || self.player.is_song_available_offline(t))
                .take(12)
                .collect();
            if !dl_list.is_empty() {
                ui.add_space(section_gap);
                self.draw_shelf_section(ui, ctx, snap, pal, now_s, "home_offline", "", i18n::tr(lang, "Your offline mixes"), &dl_list);
            }
            let recent_list: Vec<Track> = snap
                .recently_played
                .iter()
                .filter(|t| !offline_only || self.player.is_song_available_offline(t))
                .take(12)
                .cloned()
                .collect();
            if !recent_list.is_empty() {
                ui.add_space(section_gap);
                let sec_title = if visible_colls.is_empty() {
                    i18n::tr(lang, "Jump Back In")
                } else {
                    i18n::tr(lang, "Recently Played")
                };
                self.draw_shelf_section(ui, ctx, snap, pal, now_s, "jump_back_in", "", sec_title, &recent_list);
            }

            let mut top_played: Vec<(u32, Track)> = snap
                .play_counts
                .iter()
                .filter_map(|(id, &cnt)| {
                    if cnt > 0 {
                        snap.track_store
                            .get(id)
                            .filter(|t| !offline_only || self.player.is_song_available_offline(t))
                            .cloned()
                            .map(|t| (cnt, t))
                    } else {
                        None
                    }
                })
                .collect();
            top_played.sort_by(|a, b| b.0.cmp(&a.0));
            if !top_played.is_empty() {
                let top_list: Vec<Track> = top_played.into_iter().take(12).map(|(_, t)| t).collect();
                ui.add_space(section_gap);
                self.draw_shelf_section(ui, ctx, snap, pal, now_s, "most_played", "", i18n::tr(lang, "Most Played"), &top_list);
            }

            // YouTube Music Charts & Moods Feed Rows (hidden in Offline-Only mode)
            if !offline_only {
                for row in &feed_snap {
                    ui.add_space(section_gap);
                    self.draw_shelf_section(ui, ctx, snap, pal, now_s, &row.key, &row.subtitle, &row.title, &row.tracks);
                }

                // Expandable Home Feed (infinite scroll + manual button matching HomeView.tsx)
                let loading_more = *self.home_feed_loading_more.lock().unwrap();
                let exhausted = *self.home_feed_exhausted.lock().unwrap();
                if !exhausted {
                    ui.add_space(section_gap);
                    ui.vertical_centered(|ui| {
                        if loading_more {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new("Discovering more music...").size(13.0).color(pal.text_secondary));
                            });
                        } else if pill_btn(ui, "Load more recommendations", false, pal).clicked() {
                            trigger_load_more = true;
                        }
                    });
                }
            }

            ui.add_space(18.0);
        });

        let feed_len_ok = !offline_only && !self.home_feed.lock().unwrap().is_empty();
        let near_bottom = feed_len_ok
            && home_scroll_out.content_size.y > home_scroll_out.inner_rect.height() + 40.0
            && home_scroll_out.state.offset.y + home_scroll_out.inner_rect.height()
                >= home_scroll_out.content_size.y - 160.0;
        if !offline_only
            && (trigger_load_more || near_bottom)
            && !*self.home_feed_loading_more.lock().unwrap()
            && !*self.home_feed_exhausted.lock().unwrap()
        {
            *self.home_feed_loading_more.lock().unwrap() = true;
            let existing: Vec<String> = self
                .home_feed
                .lock()
                .unwrap()
                .iter()
                .map(|r| r.key.clone())
                .collect();
            let p = self.player.clone();
            let hf_arc = self.home_feed.clone();
            let busy_arc = self.home_feed_loading_more.clone();
            let exh_arc = self.home_feed_exhausted.clone();
            let egui_ctx = ctx.clone();
            self.player.runtime.spawn(async move {
                let more = p.youtube.fetch_extra_home_rows(&existing).await;
                if more.is_empty() {
                    *exh_arc.lock().unwrap() = true;
                } else {
                    let mut g = hf_arc.lock().unwrap();
                    for r in more {
                        if !g.iter().any(|x| x.key == r.key) {
                            g.push(r);
                        }
                    }
                    p.save_cached_home_feed(&g);
                }
                *busy_arc.lock().unwrap() = false;
                egui_ctx.request_repaint();
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_quick_pick_tile(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        now_s: f32,
        track: &Track,
        list: &[Track],
        idx: usize,
        width: f32,
    ) {
        let compact = snap.settings.compact_view || snap.settings.icon_size == "compact";
        let large = snap.settings.icon_size == "large";
        let tile_h = if compact { 56.0 } else if large { 78.0 } else { 64.0 };
        let art_sz = tile_h - 8.0;
        let is_cur = snap.current_track.as_ref().map(|c| c.id == track.id).unwrap_or(false);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, tile_h), Sense::click());
        if !ui.is_rect_visible(rect.expand(220.0)) {
            return;
        }
        let tex = track.cover_url.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(t, _)| t);
        if is_cur {
            ui.painter().rect_filled(rect, CornerRadius::same(10), with_alpha(pal.surface, 225));
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(10),
                Stroke::new(1.0_f32, with_alpha(pal.highlight, 95)),
                egui::StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(10), with_alpha(pal.card, 215));
        }

        let art_rect = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.center().y - art_sz * 0.5), Vec2::splat(art_sz));
        paint_rounded_cover(ui.painter(), art_rect, 9.0, tex.as_ref(), pal.card, pal.text_secondary);
        if resp.hovered() && !(is_cur && snap.is_playing) {
            ui.painter().rect_filled(art_rect, CornerRadius::same(9), Color32::from_black_alpha(115));
            icons::paint(ui.painter(), Icon::Play, art_rect.center(), 18.0, Color32::WHITE);
        }

        let text_left = art_rect.right() + 12.0;
        let eq_space = if is_cur && snap.is_playing { 28.0 } else { 10.0 };
        let text_w = (rect.right() - text_left - eq_space).max(40.0);
        let title_col = if is_cur { pal.highlight } else { pal.text_primary };
        let title_g = elided_galley(ui.painter(), track.title.clone(), 14.0, title_col, text_w, 1);
        let artist_g = elided_galley(ui.painter(), track.artist.clone(), 12.0, pal.text_secondary, text_w, 1);
        let total_text_h = title_g.size().y + 2.0 + artist_g.size().y;
        let text_top = rect.center().y - total_text_h * 0.5;
        let t_clip = Rect::from_min_size(Pos2::new(text_left, text_top), Vec2::new(text_w, title_g.size().y + 2.0));
        let a_clip = Rect::from_min_size(Pos2::new(text_left, text_top + title_g.size().y + 2.0), Vec2::new(text_w, artist_g.size().y + 2.0));
        ui.painter().with_clip_rect(t_clip).galley(t_clip.left_top(), title_g, title_col);
        ui.painter().with_clip_rect(a_clip).galley(a_clip.left_top(), artist_g, pal.text_secondary);

        if is_cur && snap.is_playing {
            paint_eq_bars(ui.painter(), Pos2::new(rect.right() - 16.0, rect.center().y), pal.highlight, now_s);
        }

        if resp.hovered() {
            self.note_hovered_track(ctx, snap, track, now_s as f64);
        }
        if resp.clicked() {
            if track.is_you_tube.unwrap_or(false) {
                self.player.play_with_radio(track.clone(), list.to_vec());
            } else {
                self.player.play_queue(list.to_vec(), idx);
            }
        }
        if resp.secondary_clicked() {
            self.open_context_menu(
                ctx,
                resp.rect.center(),
                ContextMenuTarget::Track {
                    track: track.clone(),
                    list: list.to_vec(),
                    idx,
                    playlist_id: None,
                },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mix_collage_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        title: &str,
        subtitle: &str,
        tracks: &[Track],
        card_sz: f32,
    ) {
        let (card_rect, resp) = ui.allocate_exact_size(Vec2::new(card_sz, card_sz + 48.0), Sense::click());
        if !ui.is_rect_visible(card_rect.expand(220.0)) {
            return;
        }
        let img_rect = Rect::from_min_size(card_rect.left_top(), Vec2::splat(card_sz));
        ui.painter().rect_filled(img_rect, CornerRadius::same(12), pal.card);

        let half = card_sz * 0.5;
        for (i, pos) in [
            Pos2::new(img_rect.left(), img_rect.top()),
            Pos2::new(img_rect.left() + half, img_rect.top()),
            Pos2::new(img_rect.left(), img_rect.top() + half),
            Pos2::new(img_rect.left() + half, img_rect.top() + half),
        ]
        .iter()
        .enumerate()
        {
            let t = &tracks[i % tracks.len()];
            let tex = t.cover_url.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(h, _)| h);
            let q_rect = Rect::from_min_size(*pos, Vec2::splat(half));
            let cr = match i {
                0 => CornerRadius { nw: 12, ne: 0, sw: 0, se: 0 },
                1 => CornerRadius { nw: 0, ne: 12, sw: 0, se: 0 },
                2 => CornerRadius { nw: 0, ne: 0, sw: 12, se: 0 },
                _ => CornerRadius { nw: 0, ne: 0, sw: 0, se: 12 },
            };
            paint_cover_with_corners(
                ui.painter(),
                q_rect,
                cr,
                tex.as_ref(),
                pal.card,
                pal.text_secondary,
                false,
            );
        }
        ui.painter().rect_stroke(
            img_rect,
            CornerRadius::same(12),
            Stroke::new(
                if resp.hovered() { 1.5_f32 } else { 1.0_f32 },
                if resp.hovered() { with_alpha(pal.highlight, 185) } else { Color32::from_white_alpha(20) },
            ),
            egui::StrokeKind::Inside,
        );
        // Subtle "MIX" badge matching "ALBUM" / "PLAYLIST" in Jump Back In
        let kb = Rect::from_min_size(img_rect.left_top() + Vec2::splat(8.0), Vec2::new(40.0, 18.0));
        ui.painter().rect_filled(kb, CornerRadius::same(9), Color32::from_black_alpha(185));
        ui.painter().text(kb.center(), egui::Align2::CENTER_CENTER, "MIX", egui::FontId::proportional(9.5), pal.on_dark());

        // Uniform 2-line title + subtitle aligned below the square artwork (matching every other shelf card)
        let title_g = elided_galley(ui.painter(), title.to_string(), 13.5, pal.text_primary, card_sz, 1);
        let sub_g = elided_galley(ui.painter(), subtitle.to_string(), 12.0, pal.text_secondary, card_sz, 1);
        let t_pos = Pos2::new(card_rect.left(), img_rect.bottom() + 6.0);
        let s_pos = Pos2::new(card_rect.left(), img_rect.bottom() + 24.0);
        ui.painter().galley(t_pos, title_g, pal.text_primary);
        ui.painter().galley(s_pos, sub_g, pal.text_secondary);

        // Floating Save Mix button top-right
        let save_c = Pos2::new(img_rect.right() - 20.0, img_rect.top() + 20.0);
        let save_r = Rect::from_center_size(save_c, Vec2::splat(28.0));
        let save_resp = ui.interact(save_r, Id::new(("save_mix", title)), Sense::click());
        let saved = self.saved_mix_names.contains(title);
        ui.painter().circle_filled(save_c, 14.0, Color32::from_black_alpha(165));
        icons::paint(
            ui.painter(),
            if saved { Icon::Check } else { Icon::ListPlus },
            save_c,
            14.0,
            if saved { pal.on_dark() } else { Color32::WHITE },
        );
        if save_resp
            .on_hover_text(if saved { "Saved to playlists" } else { "Save as playlist" })
            .clicked()
            && !saved
        {
            self.player.save_mix_as_playlist(title, subtitle, tracks.to_vec());
            self.saved_mix_names.insert(title.to_string());
            self.show_toast(format!("Saved '{title}' to your playlists"), ctx.input(|i| i.time));
            return;
        }

        // Hover Play circle bottom-right for instant playback (clicking rest of card opens Mix Detail View)
        let play_c = Pos2::new(img_rect.right() - 24.0, img_rect.bottom() - 24.0);
        let play_r = Rect::from_center_size(play_c, Vec2::splat(34.0));
        let play_resp = ui.interact(play_r, Id::new(("play_mix_now", title)), Sense::click());
        if resp.hovered() || play_resp.hovered() {
            let rad = if play_resp.hovered() { 17.5 } else { 16.0 };
            ui.painter().circle_filled(play_c, rad, pal.highlight);
            icons::paint(ui.painter(), Icon::Play, play_c, 15.0, pal.text_inverse);
        }
        if play_resp.on_hover_text("Play mix now").clicked() && !tracks.is_empty() {
            self.player.play_queue(tracks.to_vec(), 0);
            return;
        }

        if resp.clicked() && !tracks.is_empty() {
            self.collection = Some(CollectionKind::Mix {
                title: title.to_string(),
                subtitle: subtitle.to_string(),
                tracks: tracks.to_vec(),
            });
            self.active_artist = None;
            self.coll_filter.clear();
            self.coll_sort = CollSort::Default;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_shelf_section(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        now_s: f32,
        strip_id: &str,
        subtitle: &str,
        title: &str,
        list: &[Track],
    ) {
        let mut off = *self.home_strip_scroll.get(strip_id).unwrap_or(&0.0);
        let (d_off, _) = draw_home_shelf_header(ui, strip_id, subtitle, title, list.len() > 3, None, pal);
        off = (off + d_off).max(0.0);
        ui.add_space(10.0);
        let compact_s = snap.settings.compact_view || snap.settings.icon_size == "compact";
        let large_s = snap.settings.icon_size == "large";
        let (_, gap_s) = home_card_dims(compact_s, large_s);
        let out = egui::ScrollArea::horizontal()
            .id_salt(("home_strip", strip_id))
            .horizontal_scroll_offset(off)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (idx, t) in list.iter().enumerate() {
                        self.draw_track_card(ui, ctx, snap, pal, now_s, strip_id, t, list, idx);
                        ui.add_space(gap_s);
                    }
                });
            });
        self.home_strip_scroll.insert(strip_id.to_string(), out.state.offset.x);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_track_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        now_s: f32,
        strip_id: &str,
        track: &Track,
        list: &[Track],
        idx: usize,
    ) {
        let compact = snap.settings.compact_view || snap.settings.icon_size == "compact";
        let large = snap.settings.icon_size == "large";
        let is_cur = snap.current_track.as_ref().map(|c| c.id == track.id).unwrap_or(false);
        let (card_sz, _) = home_card_dims(compact, large);
        ui.push_id((strip_id, idx, &track.id), |ui| {
            ui.allocate_ui_with_layout(Vec2::new(card_sz, card_sz + 48.0), Layout::top_down(Align::LEFT), |ui| {
                let (art_rect, resp) = ui.allocate_exact_size(Vec2::splat(card_sz), Sense::click());
                let visible = ui.is_rect_visible(art_rect.expand(220.0));
                let tex = if visible {
                    track.cover_url.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(t, _)| t)
                } else {
                    None
                };
                if visible {
                    paint_rounded_cover(ui.painter(), art_rect, 12.0, tex.as_ref(), pal.card, pal.text_secondary);
                    if resp.hovered() {
                        ui.painter().rect_stroke(
                            art_rect,
                            CornerRadius::same(12),
                            Stroke::new(1.5_f32, with_alpha(pal.highlight, 185)),
                            egui::StrokeKind::Inside,
                        );
                        paint_vertical_gradient(
                            ui.painter(),
                            Rect::from_min_max(Pos2::new(art_rect.left(), art_rect.bottom() - 48.0), art_rect.right_bottom()),
                            Color32::TRANSPARENT,
                            Color32::from_black_alpha(150),
                        );
                        let play_c = Pos2::new(art_rect.right() - 24.0, art_rect.bottom() - 24.0);
                        ui.painter().circle_filled(play_c, 16.5, pal.highlight);
                        icons::paint(ui.painter(), Icon::Play, play_c, 14.5, pal.text_inverse);
                    } else if is_cur && snap.is_playing {
                        let eq_bg = Rect::from_min_size(Pos2::new(art_rect.right() - 34.0, art_rect.bottom() - 28.0), Vec2::new(26.0, 20.0));
                        ui.painter().rect_filled(eq_bg, CornerRadius::same(6), Color32::from_black_alpha(180));
                        paint_eq_bars(ui.painter(), eq_bg.center(), pal.on_dark(), now_s);
                    }
                }

                ui.add_space(6.0);
                ui.set_max_width(card_sz);
                ui.add(egui::Label::new(RichText::new(&track.title).strong().size(13.5).color(if is_cur { pal.highlight } else { pal.text_primary })).truncate());
                ui.add(egui::Label::new(RichText::new(&track.artist).size(12.0).color(pal.text_secondary)).truncate());

                if resp.hovered() {
                    self.note_hovered_track(ctx, snap, track, now_s as f64);
                }
                if resp.clicked() {
                    if strip_id == "art_videos" || !track.is_you_tube.unwrap_or(false) {
                        self.player.play_queue(list.to_vec(), idx);
                    } else {
                        self.player.play_with_radio(track.clone(), list.to_vec());
                    }
                }
                if resp.secondary_clicked() {
                    self.open_context_menu(
                        ctx,
                        resp.rect.center(),
                        ContextMenuTarget::Track {
                            track: track.clone(),
                            list: list.to_vec(),
                            idx,
                            playlist_id: None,
                        },
                    );
                }
            });
        });
    }

    fn draw_search(&mut self, ui: &mut Ui, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette, now_s: f32) {
        let offline_only = self.player.offline_only();
        let lang = snap.settings.language.as_str();
        ui.horizontal(|ui| {
            if !self.submitted_query.is_empty()
                && icon_btn(ui, "search_back", Icon::ChevronLeft, 32.0, 20.0, pal.text_primary, pal.card).clicked()
            {
                self.search_input.clear();
                self.submitted_query.clear();
                self.suggest_selected_idx = None;
                *self.search_results.lock().unwrap() = FullSearchResults::default();
                *self.search_loading_more.lock().unwrap() = false;
                *self.search_artists_loading_more.lock().unwrap() = false;
                *self.search_albums_loading_more.lock().unwrap() = false;
                *self.search_playlists_loading_more.lock().unwrap() = false;
            }
            ui.vertical(|ui| {
                let heading = if self.submitted_query.is_empty() {
                    i18n::tr(lang, "Search")
                } else {
                    "Search results"
                };
                ui.label(RichText::new(heading).strong().size(28.0).color(pal.text_primary));
                if !self.submitted_query.is_empty() {
                    ui.label(RichText::new(format!("for \"{}\"", self.submitted_query)).size(13.5).color(pal.text_secondary));
                }
            });
        });

        if offline_only {
            let is_auto = self.player.is_auto_offline() && !self.player.manual_offline_only();
            ui.add_space(8.0);
            let off_col = if is_auto {
                Color32::from_rgb(249, 115, 22)
            } else {
                Color32::from_rgb(251, 191, 36)
            };
            egui::Frame::NONE
                .fill(with_alpha(off_col, 20))
                .stroke(Stroke::new(1.0_f32, with_alpha(off_col, 130)))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        icons::paint(ui.painter(), Icon::Plane, ir.center(), 15.0, off_col);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if is_auto {
                                    "No Internet Connection"
                                } else {
                                    i18n::tr(lang, "Offline Mode")
                                })
                                .strong()
                                .size(13.0)
                                .color(off_col),
                            );
                            ui.label(
                                RichText::new("Online search is paused. Showing downloaded & local songs in your library.")
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let btn_lbl = if is_auto { "Retry" } else { "Go Online" };
                            if pill_btn(ui, btn_lbl, true, pal).clicked() {
                                if is_auto {
                                    self.player.recheck_network_now();
                                    self.show_toast("Checking internet connection...", now_s as f64);
                                } else {
                                    self.player.set_offline_only(false);
                                    self.show_toast("Offline Mode disabled — streaming restored.", now_s as f64);
                                }
                            }
                        });
                    });
                });
        }

        ui.add_space(10.0);
        let pill_w = ui.available_width().max(260.0);
        let mut edit_focused = false;
        let mut edit_lost_focus = false;
        let mut edit_pointer = false;
        egui::Frame::NONE
            .fill(pal.surface)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(99))
            .inner_margin(egui::Margin::symmetric(14, 6))
            .show(ui, |ui| {
                ui.set_width((pill_w - 30.0).max(200.0));
                ui.horizontal(|ui| {
                    let (ico_r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    icons::paint(ui.painter(), Icon::Search, ico_r.center(), 16.0, pal.text_secondary);
                    let edit_w = (ui.available_width() - 34.0).max(120.0);
                    let edit = ui.add_sized(
                        Vec2::new(edit_w, 26.0),
                        egui::TextEdit::singleline(&mut self.search_input)
                            .frame(egui::Frame::NONE)
                            .hint_text("Songs, artists, albums, lyrics, or paste a link..."),
                    );
                    if self.focus_search_next {
                        edit.request_focus();
                        self.focus_search_next = false;
                        self.suggestions_open = true;
                    }
                    edit_focused = edit.has_focus();
                    edit_lost_focus = edit.lost_focus();
                    edit_pointer = edit.contains_pointer();
                    if edit.gained_focus() || edit.changed() {
                        self.suggestions_open = true;
                    }
                    if edit.changed() {
                        let t = ctx.input(|i| i.time);
                        self.last_suggest_at = Some(t);
                        self.suggest_selected_idx = None;
                    }
                    if edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.suggestions_open = false;
                        self.suggest_selected_idx = None;
                    }
                    if *self.searching.lock().unwrap() {
                        ui.spinner();
                    } else if !self.search_input.is_empty()
                        && icon_btn(ui, "clear_search", Icon::Close, 24.0, 13.0, pal.text_secondary, pal.card).clicked()
                    {
                        self.search_input.clear();
                        self.submitted_query.clear();
                        self.suggestions_open = false;
                        self.suggest_selected_idx = None;
                        *self.search_results.lock().unwrap() = FullSearchResults::default();
                    }
                });
            });

        // Live Suggestions Dropdown while typing (with Arrow Up/Down + Enter keyboard nav).
        // Keep open across pointer-down focus loss so clicking a suggestion still fires `.clicked()`.
        let typed = self.search_input.trim().to_string();
        if typed.is_empty() || typed.eq_ignore_ascii_case(&self.submitted_query) {
            self.suggestions_open = false;
            self.suggest_selected_idx = None;
        }
        let mut enter_handled = false;
        if (edit_focused || self.suggestions_open)
            && !typed.is_empty()
            && !typed.eq_ignore_ascii_case(&self.submitted_query)
        {
            let (sq, sug_list) = self.suggestions.lock().unwrap().clone();
            let (pq, raw_previews) = self.suggestion_previews.lock().unwrap().clone();
            let mut combined: Vec<String> = self
                .search_history
                .iter()
                .filter(|h| h.to_ascii_lowercase().contains(&typed.to_ascii_lowercase()))
                .take(3)
                .cloned()
                .collect();
            if sq.eq_ignore_ascii_case(&typed) {
                for s in sug_list {
                    if !combined.iter().any(|c| c.eq_ignore_ascii_case(&s)) {
                        combined.push(s);
                    }
                }
            }
            combined.truncate(5);
            let previews: Vec<SearchPreviewItem> = if pq.eq_ignore_ascii_case(&typed) {
                raw_previews
            } else {
                Vec::new()
            };
            let total_rows = combined.len() + previews.len();
            if total_rows > 0 {
                if edit_focused {
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                        self.suggest_selected_idx = Some(match self.suggest_selected_idx {
                            Some(cur) => (cur + 1) % total_rows,
                            None => 0,
                        });
                    } else if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                        self.suggest_selected_idx = Some(match self.suggest_selected_idx {
                            Some(0) | None => total_rows - 1,
                            Some(cur) => cur - 1,
                        });
                    }
                }
                if self.suggest_selected_idx.is_some_and(|idx| idx >= total_rows) {
                    self.suggest_selected_idx = None;
                }
                let mut picked_sug: Option<String> = None;
                let mut picked_preview: Option<SearchPreviewItem> = None;
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Some(sel) = self.suggest_selected_idx {
                        enter_handled = true;
                        if sel < combined.len() {
                            picked_sug = Some(combined[sel].clone());
                        } else if let Some(item) = previews.get(sel - combined.len()) {
                            picked_preview = Some(item.clone());
                        }
                    }
                }
                ui.add_space(4.0);
                let drop_resp = egui::Frame::NONE
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        let has_text_sugs = !combined.is_empty();
                        for (i, s) in combined.iter().enumerate() {
                            let selected = self.suggest_selected_idx == Some(i);
                            if modal_menu_row(ui, ("sug", i, s), Icon::Search, s, selected, pal).clicked() {
                                picked_sug = Some(s.clone());
                            }
                        }
                        if !previews.is_empty() {
                            if has_text_sugs {
                                ui.add_space(4.0);
                                ui.separator();
                                ui.add_space(2.0);
                            }
                            for (pi, item) in previews.iter().enumerate() {
                                let row_idx = combined.len() + pi;
                                let selected = self.suggest_selected_idx == Some(row_idx);
                                ui.push_id(("sug_prev", pi, &item.title), |ui| {
                                    let rw = ui.available_width().max(200.0);
                                    let (rr, resp) = ui.allocate_exact_size(Vec2::new(rw, 48.0), Sense::click());
                                    if resp.hovered() || selected {
                                        let bg = if selected {
                                            with_alpha(pal.highlight, 42)
                                        } else {
                                            with_alpha(pal.card, 200)
                                        };
                                        ui.painter().rect_filled(rr, CornerRadius::same(10), bg);
                                    }
                                    let art_r = Rect::from_center_size(Pos2::new(rr.left() + 26.0, rr.center().y), Vec2::splat(36.0));
                                    let is_artist = item.browse_id.as_deref().is_some_and(|b| b.starts_with("UC"));
                                    let tex = if !item.thumbnail.is_empty() {
                                        self.covers.get(ctx, &item.thumbnail).map(|(h, _)| h)
                                    } else {
                                        None
                                    };
                                    paint_rounded_cover(
                                        ui.painter(),
                                        art_r,
                                        if is_artist { 18.0 } else { 7.0 },
                                        tex.as_ref(),
                                        pal.card,
                                        pal.text_secondary,
                                    );
                                    let tx = art_r.right() + 10.0;
                                    let tw = (rr.right() - tx - 10.0).max(80.0);
                                    let tg = elided_galley(ui.painter(), item.title.clone(), 13.5, pal.text_primary, tw, 1);
                                    if item.subtitle.is_empty() {
                                        ui.painter().galley(Pos2::new(tx, rr.center().y - tg.size().y * 0.5), tg, pal.text_primary);
                                    } else {
                                        let sg = elided_galley(ui.painter(), item.subtitle.clone(), 11.5, pal.text_secondary, tw, 1);
                                        ui.painter().galley(Pos2::new(tx, rr.center().y - tg.size().y * 0.95), tg, pal.text_primary);
                                        ui.painter().galley(Pos2::new(tx, rr.center().y + 1.5), sg, pal.text_secondary);
                                    }
                                    if resp.clicked() {
                                        picked_preview = Some(item.clone());
                                    }
                                });
                            }
                        }
                    });
                if let Some(s) = picked_sug {
                    self.suggestions_open = false;
                    self.suggest_selected_idx = None;
                    self.trigger_search(&s, ctx);
                    return;
                }
                if let Some(item) = picked_preview {
                    self.suggestions_open = false;
                    self.suggest_selected_idx = None;
                    if item.video_id.is_some() {
                        let artist_guess = item
                            .subtitle
                            .split('•')
                            .nth(1)
                            .map(|s| s.trim())
                            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("YouTube Music"));
                        let search_q = match artist_guess {
                            Some(artist)
                                if !item
                                    .title
                                    .to_ascii_lowercase()
                                    .contains(&artist.to_ascii_lowercase()) =>
                            {
                                format!("{} {}", item.title, artist)
                            }
                            _ => item.title,
                        };
                        self.search_mode = SearchMode::All;
                        self.trigger_search(&search_q, ctx);
                    } else if let Some(bid) = item.browse_id {
                        if bid.starts_with("UC") {
                            self.record_recent_artist(&item.title, (!item.thumbnail.is_empty()).then_some(item.thumbnail));
                            self.open_artist_with_id(&item.title, Some(bid), ctx);
                        } else {
                            self.open_remote_collection_with_thumb(
                                item.title,
                                item.subtitle,
                                bid,
                                (!item.thumbnail.is_empty()).then_some(item.thumbnail),
                                ctx,
                            );
                        }
                    } else {
                        self.trigger_search(&item.title, ctx);
                    }
                    return;
                }
                if !edit_focused
                    && ((ctx.input(|i| i.pointer.any_released())
                        && !drop_resp.response.contains_pointer()
                        && !edit_pointer)
                        || ctx.input(|i| i.key_pressed(egui::Key::Escape)))
                {
                    self.suggestions_open = false;
                    self.suggest_selected_idx = None;
                }
            }
        }
        if !enter_handled
            && (edit_focused || edit_lost_focus)
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && !self.search_input.trim().is_empty()
        {
            let q = self.search_input.clone();
            self.trigger_search(&q, ctx);
        }

        ui.add_space(12.0);
        if self.submitted_query.is_empty() {
            egui::ScrollArea::vertical().id_salt("search_empty_scroll").show(ui, |ui| {
                // RECENTLY OPENED (tracks & artists opened from Search, matching SearchView.tsx)
                if !self.recent_search_items.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("RECENTLY OPENED").size(12.0).strong().color(pal.text_secondary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(egui::Label::new(RichText::new("Clear").size(12.5).color(pal.text_secondary)).sense(Sense::click()))
                                .clicked()
                            {
                                self.recent_search_items.clear();
                                self.player.clear_recent_search_items();
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let mut remove_key: Option<String> = None;
                    let mut open_artist_item: Option<(String, Option<String>)> = None;
                    let mut play_track_item: Option<Track> = None;
                    let items_snapshot = self.recent_search_items.clone();
                    egui::ScrollArea::horizontal().id_salt("search_recent_opened").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (ri, item) in items_snapshot.iter().enumerate() {
                                let is_artist = item.kind == "artist";
                                let title = if is_artist {
                                    item.artist_name.as_deref().unwrap_or("Artist")
                                } else {
                                    item.track.as_ref().map(|t| t.title.as_str()).unwrap_or("Track")
                                };
                                let subtitle = if is_artist {
                                    "Artist"
                                } else {
                                    item.track.as_ref().map(|t| t.artist.as_str()).unwrap_or("")
                                };
                                let thumb = item
                                    .thumbnail
                                    .as_deref()
                                    .or_else(|| item.track.as_ref().and_then(|t| t.cover_url.as_deref()));
                                let tex = thumb.and_then(|u| self.covers.get(ctx, u)).map(|(h, _)| h);
                                ui.push_id(("sr_rec_item", ri, item.key()), |ui| {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(98.0, 144.0),
                                        Layout::top_down(if is_artist { Align::Center } else { Align::LEFT }),
                                        |ui| {
                                            let (img_r, img_resp) = ui.allocate_exact_size(Vec2::splat(96.0), Sense::click());
                                            let rad = if is_artist { 48.0 } else { 12.0 };
                                            paint_rounded_cover(ui.painter(), img_r, rad, tex.as_ref(), pal.card, pal.text_secondary);
                                            let card_hovered = ui.rect_contains_pointer(img_r);
                                            let del_c = Pos2::new(img_r.right() - 13.0, img_r.top() + 13.0);
                                            let del_r = Rect::from_center_size(del_c, Vec2::splat(22.0));
                                            let pointer_on_del = card_hovered
                                                && ctx.input(|i| {
                                                    i.pointer
                                                        .hover_pos()
                                                        .or_else(|| i.pointer.interact_pos())
                                                        .is_some_and(|p| del_r.contains(p))
                                                });
                                            let mut del_clicked = false;
                                            if card_hovered {
                                                let del_resp = ui
                                                    .interact(del_r, Id::new(("sr_rec_del", ri, item.key())), Sense::click())
                                                    .on_hover_text("Remove");
                                                let del_bg = if del_resp.hovered() {
                                                    Color32::from_rgba_unmultiplied(220, 38, 38, 235)
                                                } else {
                                                    Color32::from_black_alpha(190)
                                                };
                                                ui.painter().circle_filled(del_c, 11.0, del_bg);
                                                icons::paint(ui.painter(), Icon::Close, del_c, 10.5, Color32::WHITE);
                                                if del_resp.clicked() {
                                                    del_clicked = true;
                                                    remove_key = Some(item.key());
                                                }
                                            }
                                            ui.add_space(6.0);
                                            ui.set_max_width(96.0);
                                            ui.add(egui::Label::new(RichText::new(title).strong().size(12.5).color(pal.text_primary)).truncate());
                                            ui.add(egui::Label::new(RichText::new(subtitle).size(11.0).color(pal.text_secondary)).truncate());
                                            if !del_clicked && !pointer_on_del && img_resp.clicked() {
                                                if is_artist {
                                                    open_artist_item = Some((title.to_string(), item.thumbnail.clone()));
                                                } else if let Some(ref trk) = item.track {
                                                    play_track_item = Some(trk.clone());
                                                }
                                            }
                                            if !del_clicked && !pointer_on_del && img_resp.secondary_clicked() && !is_artist {
                                                if let Some(ref trk) = item.track {
                                                    self.open_context_menu(
                                                        ctx,
                                                        img_resp.interact_pointer_pos().unwrap_or(img_r.center()),
                                                        ContextMenuTarget::Track {
                                                            track: trk.clone(),
                                                            list: vec![trk.clone()],
                                                            idx: 0,
                                                            playlist_id: None,
                                                        },
                                                    );
                                                }
                                            }
                                        },
                                    );
                                });
                                ui.add_space(12.0);
                            }
                        });
                    });
                    if let Some(k) = remove_key {
                        self.recent_search_items.retain(|x| x.key() != k);
                        self.player.remove_recent_search_item(&k);
                    } else if let Some((aname, athumb)) = open_artist_item {
                        self.record_recent_artist(&aname, athumb);
                        self.open_artist(&aname, ctx);
                        return;
                    } else if let Some(trk) = play_track_item {
                        self.record_recent_track(&trk);
                        if trk.is_you_tube.unwrap_or(false) {
                            self.player.play_with_artist_top(trk.clone(), vec![trk]);
                        } else {
                            self.player.play_queue(vec![trk], 0);
                        }
                    }
                    ui.add_space(14.0);
                }

                if !self.search_history.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("RECENT SEARCHES").size(12.0).strong().color(pal.text_secondary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Label::new(RichText::new("Clear all").size(12.5).color(pal.text_secondary)).sense(Sense::click())).clicked() {
                                self.search_history.clear();
                                self.player.clear_search_history();
                                self.recent_search_items.clear();
                                self.player.clear_recent_search_items();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let mut rm_idx = None;
                    let mut run_term = None;
                    for (i, q) in self.search_history.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let (r, resp) = ui.allocate_exact_size(Vec2::new((ui.available_width() - 36.0).max(160.0), 34.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, CornerRadius::same(8), with_alpha(pal.card, 140));
                            }
                            icons::paint(ui.painter(), Icon::Search, Pos2::new(r.left() + 12.0, r.center().y), 14.0, pal.text_secondary);
                            ui.painter().text(Pos2::new(r.left() + 34.0, r.center().y), egui::Align2::LEFT_CENTER, q, egui::FontId::proportional(14.0), pal.text_primary);
                            if resp.clicked() {
                                run_term = Some(q.clone());
                            }
                            if icon_btn(ui, ("rm_hist", i), Icon::Close, 28.0, 13.0, pal.text_secondary, pal.card).clicked() {
                                rm_idx = Some(i);
                            }
                        });
                    }
                    if let Some(i) = rm_idx {
                        let removed = self.search_history.remove(i);
                        self.player.remove_search_history(&removed);
                    }
                    if let Some(t) = run_term {
                        self.trigger_search(&t, ctx);
                    }
                    ui.add_space(14.0);
                }
                ui.label(RichText::new("TRENDING ARTISTS & GENRES").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for &term in TRENDING_QUERIES {
                        if pill_btn(ui, term, false, pal).clicked() {
                            self.trigger_search(term, ctx);
                        }
                    }
                });
            });
            return;
        }

        // Category Filter Chips (matching SearchView.tsx exact mode chips)
        ui.horizontal_wrapped(|ui| {
            for (mode, lbl) in [
                (SearchMode::All, "Results"),
                (SearchMode::InLibrary, "Your library"),
                (SearchMode::Songs, "Songs"),
                (SearchMode::Artists, "Artists"),
                (SearchMode::Albums, "Albums"),
                (SearchMode::Videos, "Videos"),
                (SearchMode::Playlists, "Community Playlists"),
            ] {
                if pill_btn(ui, lbl, self.search_mode == mode, pal).clicked() {
                    self.search_mode = mode;
                }
            }
        });
        ui.add_space(10.0);

        let res = self.search_results.lock().unwrap().clone();
        let q_low = self.submitted_query.to_ascii_lowercase();

        // Clickable spelling recovery banner ("Showing results for" / "Did you mean").
        let correction = res
            .showing_results_for
            .as_deref()
            .map(|c| ("Showing results for", c))
            .or_else(|| res.did_you_mean.as_deref().map(|c| ("Did you mean", c)));
        if let Some((label, corrected)) = correction {
            if !offline_only && !corrected.eq_ignore_ascii_case(&self.submitted_query) {
                let mut run_corrected: Option<String> = None;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{label}:")).size(12.5).color(pal.text_secondary));
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(corrected)
                                    .size(12.5)
                                    .strong()
                                    .italics()
                                    .color(pal.highlight),
                            )
                            .sense(Sense::click()),
                        )
                        .clicked()
                    {
                        run_corrected = Some(corrected.to_string());
                    }
                });
                ui.add_space(6.0);
                if let Some(c) = run_corrected {
                    self.trigger_search(&c, ctx);
                    return;
                }
            }
        }

        // Ranked multi-word + typo-tolerant local library search.
        let mut lib_pl_scored: Vec<(i32, _)> = snap
            .playlists
            .iter()
            .filter_map(|pl| {
                fuzzy_lib_match_score(&q_low, &[&pl.name]).map(|s| (s, pl.clone()))
            })
            .collect();
        lib_pl_scored.sort_by(|a, b| b.0.cmp(&a.0));
        let lib_playlists: Vec<_> = lib_pl_scored.into_iter().map(|(_, p)| p).collect();

        let mut lib_trk_scored: Vec<(i32, Track)> = snap
            .track_store
            .values()
            .filter(|t| !offline_only || self.player.is_song_available_offline(t))
            .filter_map(|t| {
                fuzzy_lib_match_score(&q_low, &[&t.title, &t.artist, &t.album])
                    .map(|s| (s, t.clone()))
            })
            .collect();
        lib_trk_scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        let lib_tracks: Vec<Track> = lib_trk_scored.into_iter().take(40).map(|(_, t)| t).collect();

        let is_searching = !offline_only && *self.searching.lock().unwrap();
        let is_loading_more = !offline_only && *self.search_loading_more.lock().unwrap();
        let is_loading_more_art = !offline_only && *self.search_artists_loading_more.lock().unwrap();
        let is_loading_more_alb = !offline_only && *self.search_albums_loading_more.lock().unwrap();
        let is_loading_more_pl = !offline_only && *self.search_playlists_loading_more.lock().unwrap();
        egui::ScrollArea::vertical().id_salt("search_results_list").show(ui, |ui| {
            let show_lib = matches!(self.search_mode, SearchMode::All | SearchMode::InLibrary);
            let show_artists = !offline_only && matches!(self.search_mode, SearchMode::All | SearchMode::Artists);
            let show_songs = !offline_only && matches!(self.search_mode, SearchMode::All | SearchMode::Songs);
            let show_playlists = !offline_only && matches!(self.search_mode, SearchMode::All | SearchMode::Playlists);
            let show_albums = !offline_only && matches!(self.search_mode, SearchMode::All | SearchMode::Albums);
            let show_videos = !offline_only && self.search_mode == SearchMode::Videos;
            let mut any_shown = false;

            // Top Result Hero Card (uses YouTube Music's real musicCardShelfRenderer when available,
            // with fallback to the top artist/song match).
            if !offline_only
                && self.search_mode == SearchMode::All
                && (res.top_result.is_some() || !res.artists.is_empty() || !res.songs.is_empty())
            {
                let effective_top: Option<TopResultCard> = res.top_result.clone().or_else(|| {
                    if let Some(a) = res.artists.first().filter(|a| {
                        let an = a.name.to_ascii_lowercase();
                        !an.is_empty() && an == q_low
                    }) {
                        Some(TopResultCard::Artist(a.clone()))
                    } else {
                        res.songs.first().cloned().map(TopResultCard::Song)
                    }
                });
                let mut opened_top_art: Option<(String, String, String)> = None;
                let mut opened_top_col: Option<(String, String, String, String)> = None;
                let mut played_top_song: Option<Track> = None;
                let mut radio_top_song: Option<Track> = None;

                if let Some(card) = effective_top {
                    any_shown = true;
                    ui.label(RichText::new("Top Result").strong().size(20.0));
                    ui.add_space(8.0);
                    egui::Frame::NONE
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(14.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| match card {
                                TopResultCard::Artist(a) => {
                                    let tex = self.covers.get(ctx, &a.thumbnail).map(|(h, _)| h);
                                    let (ar, aresp) = ui.allocate_exact_size(Vec2::splat(78.0), Sense::click());
                                    paint_rounded_cover(ui.painter(), ar, 39.0, tex.as_ref(), pal.surface, pal.text_secondary);
                                    ui.add_space(12.0);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("ARTIST").size(10.5).strong().color(pal.highlight));
                                        ui.label(RichText::new(&a.name).strong().size(21.0).color(pal.text_primary));
                                        let sub = if a.subtitle.is_empty() { "Artist profile & top songs" } else { &a.subtitle };
                                        ui.label(RichText::new(sub).size(12.5).color(pal.text_secondary));
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            if pill_btn(ui, "View Artist", true, pal).clicked() || aresp.clicked() {
                                                opened_top_art = Some((a.name.clone(), a.id.clone(), a.thumbnail.clone()));
                                            }
                                            if let Some(first_s) = res.songs.first() {
                                                if pill_btn(ui, "Play Popular", false, pal).clicked() {
                                                    played_top_song = Some(first_s.clone());
                                                }
                                            }
                                        });
                                    });
                                }
                                TopResultCard::Album(al) => {
                                    let tex = self.covers.get(ctx, &al.cover_url).map(|(h, _)| h);
                                    let (ar, aresp) = ui.allocate_exact_size(Vec2::splat(78.0), Sense::click());
                                    paint_rounded_cover(ui.painter(), ar, 12.0, tex.as_ref(), pal.surface, pal.text_secondary);
                                    ui.add_space(12.0);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("ALBUM").size(10.5).strong().color(pal.highlight));
                                        ui.label(RichText::new(&al.title).strong().size(20.0).color(pal.text_primary));
                                        ui.label(RichText::new(&al.artist).size(12.5).color(pal.text_secondary));
                                        ui.add_space(6.0);
                                        if pill_btn(ui, "Open Album", true, pal).clicked() || aresp.clicked() {
                                            opened_top_col = Some((al.title, al.artist, al.id, al.cover_url));
                                        }
                                    });
                                }
                                TopResultCard::Playlist(pl) => {
                                    let tex = self.covers.get(ctx, &pl.cover_url).map(|(h, _)| h);
                                    let (ar, aresp) = ui.allocate_exact_size(Vec2::splat(78.0), Sense::click());
                                    paint_rounded_cover(ui.painter(), ar, 12.0, tex.as_ref(), pal.surface, pal.text_secondary);
                                    ui.add_space(12.0);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("PLAYLIST").size(10.5).strong().color(pal.highlight));
                                        ui.label(RichText::new(&pl.title).strong().size(20.0).color(pal.text_primary));
                                        let sub = if pl.song_count.is_empty() {
                                            pl.author.clone()
                                        } else {
                                            format!("{} · {}", pl.author, pl.song_count)
                                        };
                                        ui.label(RichText::new(&sub).size(12.5).color(pal.text_secondary));
                                        ui.add_space(6.0);
                                        if pill_btn(ui, "Open Playlist", true, pal).clicked() || aresp.clicked() {
                                            opened_top_col = Some((pl.title, sub, pl.browse_id, pl.cover_url));
                                        }
                                    });
                                }
                                TopResultCard::Song(t) => {
                                    let tex = t.cover_url.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(h, _)| h);
                                    let (ar, aresp) = ui.allocate_exact_size(Vec2::splat(78.0), Sense::click());
                                    paint_rounded_cover(ui.painter(), ar, 12.0, tex.as_ref(), pal.surface, pal.text_secondary);
                                    ui.add_space(12.0);
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("TOP SONG").size(10.5).strong().color(pal.highlight));
                                        ui.label(RichText::new(&t.title).strong().size(20.0).color(pal.text_primary));
                                        let meta = if t.duration > 0.0 {
                                            format!("{} · {}", t.artist, format_time(t.duration))
                                        } else {
                                            t.artist.clone()
                                        };
                                        ui.label(RichText::new(meta).size(12.5).color(pal.text_secondary));
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            if pill_btn(ui, "Play", true, pal).clicked() || aresp.clicked() {
                                                played_top_song = Some(t.clone());
                                            }
                                            if t.youtube_id.is_some() && pill_btn(ui, "Start Radio", false, pal).clicked() {
                                                radio_top_song = Some(t.clone());
                                            }
                                        });
                                    });
                                }
                            });
                        });
                    ui.add_space(16.0);
                }

                if let Some((name, id, thumb)) = opened_top_art {
                    self.record_recent_artist(&name, Some(thumb));
                    self.open_artist_with_id(&name, Some(id), ctx);
                    return;
                } else if let Some((t, sub, bid, cov)) = opened_top_col {
                    let thumb = if cov.is_empty() { None } else { Some(cov) };
                    self.open_remote_collection_with_thumb(t, sub, bid, thumb, ctx);
                    return;
                } else if let Some(t) = played_top_song {
                    self.record_recent_track(&t);
                    if t.is_you_tube.unwrap_or(false) {
                        self.player.play_with_artist_top(t, res.songs.clone());
                    } else {
                        self.player.play_queue(res.songs.clone(), 0);
                    }
                } else if let Some(t) = radio_top_song {
                    self.player.start_radio(t);
                    self.show_toast("Started song radio", now_s as f64);
                }
            }

            if show_lib && (!lib_playlists.is_empty() || !lib_tracks.is_empty()) {
                any_shown = true;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("In your library").strong().size(20.0));
                    if self.search_mode == SearchMode::All && (lib_tracks.len() > 3 || lib_playlists.len() > 2) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Label::new(RichText::new("View all").size(12.5).strong().color(pal.highlight)).sense(Sense::click())).clicked() {
                                self.search_mode = SearchMode::InLibrary;
                            }
                        });
                    }
                });
                ui.add_space(6.0);
                let pl_lim = if self.search_mode == SearchMode::All { 2 } else { lib_playlists.len() };
                for (pi, pl) in lib_playlists.iter().take(pl_lim).enumerate() {
                    let cover = pl
                        .cover_url
                        .as_deref()
                        .or_else(|| pl.track_ids.first().and_then(|id| snap.track_store.get(id)).and_then(|t| t.cover_url.as_deref()))
                        .and_then(|u| self.covers.get(ctx, u))
                        .map(|(h, _)| h);
                    if collection_list_row(ui, ("sr_lib_pl", pi, &pl.id), &pl.name, &format!("Playlist · {} songs", pl.track_ids.len()), cover.as_ref(), false, pal).clicked() {
                        self.open_playlist_collection(&pl.id);
                        return;
                    }
                }
                let lim = if self.search_mode == SearchMode::All { 3 } else { lib_tracks.len() };
                for (idx, t) in lib_tracks.iter().take(lim).enumerate() {
                    self.draw_track_row(ui, ctx, snap, pal, now_s, "sr_lib", t, &lib_tracks, idx, None);
                }
                ui.add_space(14.0);
            }

            if show_artists && !res.artists.is_empty() {
                any_shown = true;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Artists").strong().size(20.0));
                    if self.search_mode == SearchMode::All && res.artists.len() > 3 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Label::new(RichText::new("View all").size(12.5).strong().color(pal.highlight)).sense(Sense::click())).clicked() {
                                self.search_mode = SearchMode::Artists;
                            }
                        });
                    }
                });
                ui.add_space(6.0);
                let lim = if self.search_mode == SearchMode::All { 3 } else { res.artists.len() };
                for (i, a) in res.artists.iter().take(lim).enumerate() {
                    let tex = self.covers.get(ctx, &a.thumbnail).map(|(h, _)| h);
                    let sub = if a.subtitle.is_empty() { "Artist" } else { &a.subtitle };
                    if collection_list_row(ui, ("sr_art", i, &a.id), &a.name, sub, tex.as_ref(), true, pal).clicked() {
                        self.record_recent_artist(&a.name, Some(a.thumbnail.clone()));
                        self.open_artist_with_id(&a.name, Some(a.id.clone()), ctx);
                        return;
                    }
                }
                if self.search_mode == SearchMode::Artists {
                    if let Some(ref tok) = res.artists_continuation {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if is_loading_more_art {
                                ui.spinner();
                                ui.label(RichText::new("Loading more artists...").size(12.5).color(pal.text_secondary));
                            } else if pill_btn(ui, "Load more artists", false, pal).clicked() {
                                *self.search_artists_loading_more.lock().unwrap() = true;
                                let p = self.player.clone();
                                let out = self.search_results.clone();
                                let flag = self.search_artists_loading_more.clone();
                                let query = self.submitted_query.clone();
                                let token = tok.clone();
                                let egui_ctx = ctx.clone();
                                self.player.runtime.spawn(async move {
                                    let (more, next_tok) = p.youtube.search_artists_page(&query, Some(&token)).await;
                                    {
                                        let mut g = out.lock().unwrap();
                                        for a in more {
                                            if !g.artists.iter().any(|e| e.id == a.id) {
                                                g.artists.push(a);
                                            }
                                        }
                                        g.artists_continuation = next_tok;
                                    }
                                    *flag.lock().unwrap() = false;
                                    egui_ctx.request_repaint();
                                });
                            }
                        });
                    }
                }
                ui.add_space(14.0);
            }

            if show_songs && !res.songs.is_empty() {
                any_shown = true;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Songs").strong().size(20.0));
                    if self.search_mode == SearchMode::All && res.songs.len() > 6 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Label::new(RichText::new("View all").size(12.5).strong().color(pal.highlight)).sense(Sense::click())).clicked() {
                                self.search_mode = SearchMode::Songs;
                            }
                        });
                    }
                });
                ui.add_space(6.0);
                let lim = if self.search_mode == SearchMode::All { 6 } else { res.songs.len() };
                for (idx, t) in res.songs.iter().take(lim).enumerate() {
                    self.draw_track_row(ui, ctx, snap, pal, now_s, "sr_song", t, &res.songs, idx, None);
                }
                if self.search_mode == SearchMode::Songs {
                    if let Some(ref tok) = res.songs_continuation {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if is_loading_more {
                                ui.spinner();
                                ui.label(RichText::new("Loading more songs...").size(12.5).color(pal.text_secondary));
                            } else if pill_btn(ui, "Load more songs", false, pal).clicked() {
                                *self.search_loading_more.lock().unwrap() = true;
                                let p = self.player.clone();
                                let out = self.search_results.clone();
                                let flag = self.search_loading_more.clone();
                                let token = tok.clone();
                                let egui_ctx = ctx.clone();
                                self.player.runtime.spawn(async move {
                                    let (more, next_tok) = p.youtube.search_more_tracks(&token).await;
                                    {
                                        let mut g = out.lock().unwrap();
                                        for t in more {
                                            if !g.songs.iter().any(|e| e.id == t.id) {
                                                g.songs.push(t);
                                            }
                                        }
                                        g.songs_continuation = next_tok;
                                    }
                                    *flag.lock().unwrap() = false;
                                    egui_ctx.request_repaint();
                                });
                            }
                        });
                    }
                }
                ui.add_space(14.0);
            }

            if show_playlists && !res.playlists.is_empty() {
                any_shown = true;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(i18n::tr(lang, "Community Playlists")).strong().size(20.0));
                    if self.search_mode == SearchMode::All && res.playlists.len() > 4 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Label::new(RichText::new("View all").size(12.5).strong().color(pal.highlight)).sense(Sense::click())).clicked() {
                                self.search_mode = SearchMode::Playlists;
                            }
                        });
                    }
                });
                ui.add_space(8.0);
                let mut open_pl: Option<CommunityPlaylist> = None;
                let mut save_pl: Option<CommunityPlaylist> = None;
                let mut draw_cp_card = |ui: &mut Ui, i: usize, cp: &CommunityPlaylist| {
                    ui.push_id(("sr_pl_c", i, &cp.id), |ui| {
                        ui.allocate_ui_with_layout(Vec2::new(146.0, 198.0), Layout::top_down(Align::LEFT), |ui| {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(146.0), Sense::click());
                            let tex = if ui.is_rect_visible(r.expand(220.0)) {
                                self.covers.get(ctx, &cp.cover_url).map(|(h, _)| h)
                            } else {
                                None
                            };
                            paint_rounded_cover(ui.painter(), r, 12.0, tex.as_ref(), pal.card, pal.text_secondary);
                            // Floating Save Playlist button top-right (matching SearchView.tsx FolderPlus)
                            let sv_c = Pos2::new(r.right() - 18.0, r.top() + 18.0);
                            let sv_r = Rect::from_center_size(sv_c, Vec2::splat(26.0));
                            let sv_resp = ui.interact(sv_r, Id::new(("sr_pl_sv", i, &cp.id)), Sense::click());
                            ui.painter().circle_filled(sv_c, 13.0, Color32::from_black_alpha(170));
                            icons::paint(ui.painter(), Icon::FolderPlus, sv_c, 13.0, Color32::WHITE);
                            if sv_resp.on_hover_text("Save playlist to library").clicked() {
                                save_pl = Some(cp.clone());
                            } else if resp.clicked() {
                                open_pl = Some(cp.clone());
                            }
                            ui.add_space(6.0);
                            ui.set_max_width(146.0);
                            ui.add(egui::Label::new(RichText::new(&cp.title).strong().size(13.5)).truncate());
                            ui.add(egui::Label::new(RichText::new(&cp.author).size(12.0).color(pal.text_secondary)).truncate());
                        });
                    });
                };

                if self.search_mode == SearchMode::Playlists {
                    let avail = ui.available_width().max(300.0);
                    let cols = ((avail + 12.0) / 158.0).floor().max(2.0) as usize;
                    for (ri, chunk) in res.playlists.chunks(cols).enumerate() {
                        ui.horizontal(|ui| {
                            for (ci, cp) in chunk.iter().enumerate() {
                                draw_cp_card(ui, ri * cols + ci, cp);
                                if ci + 1 < chunk.len() {
                                    ui.add_space(12.0);
                                }
                            }
                        });
                        ui.add_space(12.0);
                    }
                } else {
                    egui::ScrollArea::horizontal().id_salt("sr_playlists").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, cp) in res.playlists.iter().enumerate() {
                                draw_cp_card(ui, i, cp);
                                ui.add_space(12.0);
                            }
                        });
                    });
                }

                if let Some(ref tok) = res.playlists_continuation {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if is_loading_more_pl {
                            ui.spinner();
                            ui.label(RichText::new("Loading more playlists...").size(12.5).color(pal.text_secondary));
                        } else if pill_btn(ui, i18n::tr(lang, "Load more playlists"), false, pal).clicked() {
                            *self.search_playlists_loading_more.lock().unwrap() = true;
                            let p = self.player.clone();
                            let out = self.search_results.clone();
                            let flag = self.search_playlists_loading_more.clone();
                            let query = self.submitted_query.clone();
                            let token = tok.clone();
                            let egui_ctx = ctx.clone();
                            self.player.runtime.spawn(async move {
                                match p
                                    .youtube
                                    .search_community_playlists_page(&query, Some(&token))
                                    .await
                                {
                                    Ok((more, next_tok)) => {
                                        let mut g = out.lock().unwrap();
                                        for cp in more {
                                            if !g.playlists.iter().any(|e| {
                                                e.id == cp.id
                                                    || (!cp.browse_id.is_empty()
                                                        && e.browse_id == cp.browse_id)
                                            }) {
                                                g.playlists.push(cp);
                                            }
                                        }
                                        g.playlists_continuation = next_tok;
                                    }
                                    Err(_) => {
                                        out.lock().unwrap().playlists_continuation = None;
                                    }
                                }
                                *flag.lock().unwrap() = false;
                                egui_ctx.request_repaint();
                            });
                        }
                    });
                }

                if let Some(cp) = save_pl {
                    let p = self.player.clone();
                    let title_c = cp.title.clone();
                    let desc_c = format!("By {}", cp.author);
                    let bid_c = cp.browse_id.clone();
                    let egui_ctx = ctx.clone();
                    self.show_toast(format!("Saving '{}' to library...", cp.title), now_s as f64);
                    self.player.runtime.spawn(async move {
                        let trks = p.youtube.fetch_playlist_tracks(&bid_c).await;
                        if !trks.is_empty() {
                            p.save_mix_as_playlist(&title_c, &desc_c, trks);
                            egui_ctx.request_repaint();
                        }
                    });
                }
                if let Some(cp) = open_pl {
                    let thumb = if cp.cover_url.is_empty() { None } else { Some(cp.cover_url) };
                    self.open_remote_collection_with_thumb(
                        cp.title,
                        format!("{} · {}", cp.author, cp.song_count),
                        cp.browse_id,
                        thumb,
                        ctx,
                    );
                    return;
                }
                ui.add_space(14.0);
            }

            if show_albums && !res.albums.is_empty() {
                any_shown = true;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Albums").strong().size(20.0));
                    if self.search_mode == SearchMode::All && res.albums.len() > 4 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Label::new(RichText::new("View all").size(12.5).strong().color(pal.highlight)).sense(Sense::click())).clicked() {
                                self.search_mode = SearchMode::Albums;
                            }
                        });
                    }
                });
                ui.add_space(8.0);
                let mut open_alb: Option<(String, String, String, String)> = None;
                egui::ScrollArea::horizontal().id_salt("sr_albums").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, al) in res.albums.iter().enumerate() {
                            ui.push_id(("sr_alb_c", i, &al.id), |ui| {
                                ui.allocate_ui_with_layout(Vec2::new(146.0, 196.0), Layout::top_down(Align::LEFT), |ui| {
                                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(146.0), Sense::click());
                                    let tex = if ui.is_rect_visible(r.expand(220.0)) {
                                        self.covers.get(ctx, &al.cover_url).map(|(h, _)| h)
                                    } else {
                                        None
                                    };
                                    paint_rounded_cover(ui.painter(), r, 12.0, tex.as_ref(), pal.card, pal.text_secondary);
                                    ui.add_space(6.0);
                                    ui.set_max_width(146.0);
                                    ui.add(egui::Label::new(RichText::new(&al.title).strong().size(13.5)).truncate());
                                    ui.add(egui::Label::new(RichText::new(&al.artist).size(12.0).color(pal.text_secondary)).truncate());
                                    if resp.clicked() {
                                        open_alb = Some((al.title.clone(), al.artist.clone(), al.id.clone(), al.cover_url.clone()));
                                    }
                                });
                            });
                            ui.add_space(12.0);
                        }
                    });
                });
                if self.search_mode == SearchMode::Albums {
                    if let Some(ref tok) = res.albums_continuation {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if is_loading_more_alb {
                                ui.spinner();
                                ui.label(RichText::new("Loading more albums...").size(12.5).color(pal.text_secondary));
                            } else if pill_btn(ui, "Load more albums", false, pal).clicked() {
                                *self.search_albums_loading_more.lock().unwrap() = true;
                                let p = self.player.clone();
                                let out = self.search_results.clone();
                                let flag = self.search_albums_loading_more.clone();
                                let query = self.submitted_query.clone();
                                let token = tok.clone();
                                let egui_ctx = ctx.clone();
                                self.player.runtime.spawn(async move {
                                    let (more, next_tok) = p.youtube.search_albums_page(&query, Some(&token)).await;
                                    {
                                        let mut g = out.lock().unwrap();
                                        for al in more {
                                            if !g.albums.iter().any(|e| e.id == al.id) {
                                                g.albums.push(al);
                                            }
                                        }
                                        g.albums_continuation = next_tok;
                                    }
                                    *flag.lock().unwrap() = false;
                                    egui_ctx.request_repaint();
                                });
                            }
                        });
                    }
                }
                if let Some((t, sub, bid, cov)) = open_alb {
                    let thumb = if cov.is_empty() { None } else { Some(cov) };
                    self.open_remote_collection_with_thumb(t, sub, bid, thumb, ctx);
                    return;
                }
            }

            if show_videos && !res.videos.is_empty() {
                any_shown = true;
                ui.label(RichText::new("Videos").strong().size(20.0));
                ui.add_space(6.0);
                for (idx, t) in res.videos.iter().enumerate() {
                    self.draw_track_row(ui, ctx, snap, pal, now_s, "sr_vid", t, &res.videos, idx, None);
                }
                if let Some(ref tok) = res.videos_continuation {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if is_loading_more {
                            ui.spinner();
                            ui.label(RichText::new("Loading more videos...").size(12.5).color(pal.text_secondary));
                        } else if pill_btn(ui, "Load more videos", false, pal).clicked() {
                            *self.search_loading_more.lock().unwrap() = true;
                            let p = self.player.clone();
                            let out = self.search_results.clone();
                            let flag = self.search_loading_more.clone();
                            let token = tok.clone();
                            let egui_ctx = ctx.clone();
                            self.player.runtime.spawn(async move {
                                let (more, next_tok) = p.youtube.search_more_tracks(&token).await;
                                {
                                    let mut g = out.lock().unwrap();
                                    for t in more {
                                        if !g.videos.iter().any(|e| e.id == t.id) {
                                            g.videos.push(t);
                                        }
                                    }
                                    g.videos_continuation = next_tok;
                                }
                                *flag.lock().unwrap() = false;
                                egui_ctx.request_repaint();
                            });
                        }
                    });
                }
            }

            if !any_shown && !is_searching {
                ui.add_space(48.0);
                ui.vertical_centered(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                    ui.painter().circle_filled(ir.center(), 22.0, pal.card);
                    icons::paint(ui.painter(), Icon::Search, ir.center(), 20.0, pal.text_secondary);
                    ui.add_space(10.0);
                    ui.label(RichText::new("No results found").strong().size(17.0).color(pal.text_primary));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Try a different search term or switch categories.")
                            .size(13.0)
                            .color(pal.text_secondary),
                    );
                });
            }
        });
    }

    fn draw_artist_detail(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        now_s: f32,
        artist_name: &str,
    ) {
        let loading = *self.artist_loading.lock().unwrap();
        let detail = self.artist_cache.lock().unwrap().get(artist_name).cloned();

        egui::ScrollArea::vertical().id_salt(("artist_page", artist_name)).show(ui, |ui| {
            // Wide Artist Banner
            let w = ui.available_width().max(300.0);
            let (banner_r, _) = ui.allocate_exact_size(Vec2::new(w, 175.0), Sense::hover());
            ui.painter().rect_filled(banner_r, CornerRadius::same(16), pal.card);
            let banner_url = detail
                .as_ref()
                .map(|d| d.photo.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    snap.followed_artists
                        .iter()
                        .find(|a| a.name.eq_ignore_ascii_case(artist_name))
                        .and_then(|a| a.photo.as_deref())
                })
                .or_else(|| {
                    snap.tracks
                        .iter()
                        .find(|t| t.artist.eq_ignore_ascii_case(artist_name) && t.cover_url.as_deref().is_some_and(|u| !u.is_empty()))
                        .and_then(|t| t.cover_url.as_deref())
                });
            if let Some(url) = banner_url {
                if let Some((tex, _)) = self.covers.get_hd(ctx, url) {
                    paint_rounded_cover(ui.painter(), banner_r, 16.0, Some(&tex), pal.card, pal.text_secondary);
                }
            }
            paint_vertical_gradient(ui.painter(), banner_r, Color32::from_black_alpha(60), Color32::from_black_alpha(230));

            let back_r = Rect::from_min_size(banner_r.left_top() + Vec2::splat(12.0), Vec2::splat(34.0));
            let back_resp = ui.interact(back_r, Id::new("art_back"), Sense::click());
            ui.painter().circle_filled(back_r.center(), 17.0, Color32::from_black_alpha(160));
            icons::paint(ui.painter(), Icon::ChevronLeft, back_r.center(), 18.0, Color32::WHITE);
            if back_resp.clicked() {
                self.active_artist = None;
                return;
            }

            let disp_name = detail.as_ref().map(|d| d.name.as_str()).unwrap_or(artist_name);
            ui.painter().text(Pos2::new(banner_r.left() + 20.0, banner_r.bottom() - 36.0), egui::Align2::LEFT_BOTTOM, disp_name, egui::FontId::proportional(30.0), Color32::WHITE);
            if let Some(ref d) = detail {
                let sub = if !d.monthly_audience.is_empty() {
                    &d.monthly_audience
                } else {
                    &d.subscribers
                };
                if !sub.is_empty() {
                    ui.painter().text(Pos2::new(banner_r.left() + 20.0, banner_r.bottom() - 14.0), egui::Align2::LEFT_BOTTOM, sub, egui::FontId::proportional(13.0), Color32::from_white_alpha(200));
                }
            }

            ui.add_space(12.0);
            let Some(d) = detail else {
                if loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Loading artist...");
                    });
                }
                return;
            };

            ui.horizontal(|ui| {
                if !d.top_songs.is_empty() && pill_btn(ui, "Play All", true, pal).clicked() {
                    if snap.is_shuffle {
                        self.player.toggle_shuffle();
                    }
                    self.player.play_queue(d.top_songs.clone(), 0);
                }
                if !d.top_songs.is_empty() && pill_btn(ui, "Shuffle", snap.is_shuffle && !snap.is_smart_shuffle, pal).clicked() {
                    self.player.play_shuffled(d.top_songs.clone());
                }
                if let Some(seed) = d.top_songs.first() {
                    if seed.youtube_id.is_some() && pill_btn(ui, "Artist Radio", false, pal).clicked() {
                        self.player.start_radio(seed.clone());
                        self.show_toast(format!("Started {} radio", d.name), now_s as f64);
                    }
                }
                let is_following = snap
                    .followed_artists
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case(&d.name));
                if pill_btn(
                    ui,
                    if is_following { "★ Following" } else { "+ Follow" },
                    is_following,
                    pal,
                )
                .clicked()
                {
                    let photo_opt = if d.photo.is_empty() { None } else { Some(d.photo.clone()) };
                    let now_on = self.player.toggle_follow_artist(&d.name, photo_opt);
                    self.show_toast(
                        if now_on { format!("Following {}", d.name) } else { format!("Unfollowed {}", d.name) },
                        now_s as f64,
                    );
                }
                if pill_btn(ui, "Hide Artist", false, pal).clicked() {
                    self.player.hide_artist(&d.name);
                }
            });

            if !d.description.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new("ABOUT").size(11.5).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                let bio_text = if self.artist_bio_expanded || d.description.chars().count() <= 240 {
                    d.description.clone()
                } else {
                    format!("{}...", d.description.chars().take(240).collect::<String>())
                };
                ui.label(RichText::new(bio_text).size(12.5).color(pal.text_secondary));
                ui.horizontal(|ui| {
                    if d.description.chars().count() > 240 {
                        let lbl = if self.artist_bio_expanded { "Show less" } else { "Read more" };
                        if ui.small_button(lbl).clicked() {
                            self.artist_bio_expanded = !self.artist_bio_expanded;
                        }
                    }
                    if let Some(ref bio_url) = d.bio_url {
                        if ui
                            .add(egui::Hyperlink::from_label_and_url("Wikipedia", bio_url))
                            .clicked()
                        {
                            ctx.open_url(egui::OpenUrl::new_tab(bio_url));
                        }
                    }
                });
            }

            // Liked songs by this artist
            let norm_art = d.name.to_ascii_lowercase();
            let liked_by_artist: Vec<Track> = snap
                .favorites
                .iter()
                .filter_map(|id| snap.track_store.get(id).cloned())
                .filter(|t| {
                    let ta = t.artist.to_ascii_lowercase();
                    ta.contains(&norm_art) || norm_art.contains(&ta)
                })
                .collect();
            if !liked_by_artist.is_empty() {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Liked by You ({})", liked_by_artist.len())).strong().size(18.0));
                    if pill_btn(ui, "Play Liked", false, pal).clicked() {
                        self.player.play_queue(liked_by_artist.clone(), 0);
                    }
                });
                ui.add_space(6.0);
                for (idx, t) in liked_by_artist.iter().take(6).enumerate() {
                    self.draw_track_row(ui, ctx, snap, pal, now_s, "art_liked", t, &liked_by_artist, idx, None);
                }
            }

            if !d.top_songs.is_empty() {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Popular Songs").strong().size(20.0));
                    if d.top_songs.len() > 5 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let lbl = if self.artist_show_all_popular { "Show top 5" } else { "Show all" };
                            if pill_btn(ui, lbl, false, pal).clicked() {
                                self.artist_show_all_popular = !self.artist_show_all_popular;
                            }
                        });
                    }
                });
                ui.add_space(6.0);
                let take_n = if self.artist_show_all_popular { 30 } else { 5 };
                for (idx, t) in d.top_songs.iter().take(take_n).enumerate() {
                    ui.horizontal(|ui| {
                        let (nr, _) = ui.allocate_exact_size(Vec2::new(22.0, 24.0), Sense::hover());
                        ui.painter().text(
                            nr.center(),
                            egui::Align2::CENTER_CENTER,
                            format!("{}", idx + 1),
                            egui::FontId::proportional(13.0),
                            pal.text_secondary,
                        );
                        ui.vertical(|ui| {
                            self.draw_track_row(ui, ctx, snap, pal, now_s, "art_top", t, &d.top_songs, idx, None);
                        });
                    });
                }
            }

            if !d.albums.is_empty() {
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Albums").strong().size(20.0));
                    if d.albums.len() > 8 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let lbl = if self.artist_show_all_albums {
                                "Show less".to_string()
                            } else {
                                format!("Show all {}", d.albums.len())
                            };
                            if pill_btn(ui, &lbl, false, pal).clicked() {
                                self.artist_show_all_albums = !self.artist_show_all_albums;
                            }
                        });
                    }
                });
                ui.add_space(8.0);
                let mut open_rel = None;
                if self.artist_show_all_albums {
                    let cols = ((ui.available_width() / 160.0) as usize).max(2);
                    for row in d.albums.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (i, rel) in row.iter().enumerate() {
                                ui.push_id(("rel_alb_grid", i, &rel.id), |ui| {
                                    ui.allocate_ui_with_layout(Vec2::new(146.0, 196.0), Layout::top_down(Align::LEFT), |ui| {
                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(146.0), Sense::click());
                                        let tex = if ui.is_rect_visible(r.expand(140.0)) {
                                            self.covers.get(ctx, &rel.thumbnail).map(|(h, _)| h)
                                        } else {
                                            None
                                        };
                                        paint_rounded_cover(ui.painter(), r, 12.0, tex.as_ref(), pal.card, pal.text_secondary);
                                        ui.add_space(6.0);
                                        ui.set_max_width(146.0);
                                        ui.add(egui::Label::new(RichText::new(&rel.title).strong().size(13.5)).truncate());
                                        ui.add(egui::Label::new(RichText::new(&rel.year).size(12.0).color(pal.text_secondary)).truncate());
                                        if resp.clicked() {
                                            open_rel = Some((rel.title.clone(), d.name.clone(), rel.id.clone()));
                                        }
                                    });
                                });
                                ui.add_space(12.0);
                            }
                        });
                        ui.add_space(10.0);
                    }
                } else {
                    egui::ScrollArea::horizontal().id_salt(("art_albums", artist_name)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, rel) in d.albums.iter().take(12).enumerate() {
                                ui.push_id(("rel_alb", i, &rel.id), |ui| {
                                    ui.allocate_ui_with_layout(Vec2::new(146.0, 196.0), Layout::top_down(Align::LEFT), |ui| {
                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(146.0), Sense::click());
                                        let tex = if ui.is_rect_visible(r.expand(140.0)) {
                                            self.covers.get(ctx, &rel.thumbnail).map(|(h, _)| h)
                                        } else {
                                            None
                                        };
                                        paint_rounded_cover(ui.painter(), r, 12.0, tex.as_ref(), pal.card, pal.text_secondary);
                                        ui.add_space(6.0);
                                        ui.set_max_width(146.0);
                                        ui.add(egui::Label::new(RichText::new(&rel.title).strong().size(13.5)).truncate());
                                        ui.add(egui::Label::new(RichText::new(&rel.year).size(12.0).color(pal.text_secondary)).truncate());
                                        if resp.clicked() {
                                            open_rel = Some((rel.title.clone(), d.name.clone(), rel.id.clone()));
                                        }
                                    });
                                });
                                ui.add_space(12.0);
                            }
                        });
                    });
                }
                if let Some((t, sub, bid)) = open_rel {
                    self.open_remote_collection(t, sub, bid, ctx);
                    return;
                }
            }

            if !d.singles.is_empty() {
                ui.add_space(18.0);
                ui.label(RichText::new("Singles & EPs").strong().size(20.0));
                ui.add_space(8.0);
                let mut open_rel = None;
                egui::ScrollArea::horizontal().id_salt(("art_singles", artist_name)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, rel) in d.singles.iter().enumerate() {
                            ui.push_id(("rel_sgl", i, &rel.id), |ui| {
                                ui.allocate_ui_with_layout(Vec2::new(146.0, 196.0), Layout::top_down(Align::LEFT), |ui| {
                                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(146.0), Sense::click());
                                    let tex = if ui.is_rect_visible(r.expand(140.0)) {
                                        self.covers.get(ctx, &rel.thumbnail).map(|(h, _)| h)
                                    } else {
                                        None
                                    };
                                    paint_rounded_cover(ui.painter(), r, 12.0, tex.as_ref(), pal.card, pal.text_secondary);
                                    ui.add_space(6.0);
                                    ui.set_max_width(146.0);
                                    ui.add(egui::Label::new(RichText::new(&rel.title).strong().size(13.5)).truncate());
                                    ui.add(egui::Label::new(RichText::new(&rel.year).size(12.0).color(pal.text_secondary)).truncate());
                                    if resp.clicked() {
                                        open_rel = Some((rel.title.clone(), d.name.clone(), rel.id.clone()));
                                    }
                                });
                            });
                            ui.add_space(12.0);
                        }
                    });
                });
                if let Some((t, sub, bid)) = open_rel {
                    self.open_remote_collection(t, sub, bid, ctx);
                }
            }

            // Derived local/known Records fallback when remote discography is unavailable
            if d.albums.is_empty() && d.singles.is_empty() {
                let mut by_album: HashMap<String, Vec<Track>> = HashMap::new();
                for t in snap.track_store.values().chain(d.top_songs.iter()) {
                    let ta = t.artist.to_ascii_lowercase();
                    if !(ta.contains(&norm_art) || norm_art.contains(&ta)) {
                        continue;
                    }
                    let alb = t.album.trim();
                    if alb.is_empty()
                        || alb.eq_ignore_ascii_case("YouTube Music")
                        || alb.eq_ignore_ascii_case("Unknown Album")
                    {
                        continue;
                    }
                    let entry = by_album.entry(alb.to_string()).or_default();
                    if !entry.iter().any(|e| e.id == t.id) {
                        entry.push(t.clone());
                    }
                }
                if !by_album.is_empty() {
                    let mut recs: Vec<(String, Vec<Track>)> = by_album
                        .into_iter()
                        .map(|(alb, mut ts)| {
                            ts.sort_by(|a, b| {
                                let ha = a.cover_url.as_deref().is_some_and(|u| !u.is_empty());
                                let hb = b.cover_url.as_deref().is_some_and(|u| !u.is_empty());
                                hb.cmp(&ha).then_with(|| a.id.cmp(&b.id))
                            });
                            (alb, ts)
                        })
                        .collect();
                    recs.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
                    ui.add_space(18.0);
                    ui.label(RichText::new("Records").strong().size(20.0));
                    ui.add_space(8.0);
                    let mut play_rec: Option<Vec<Track>> = None;
                    egui::ScrollArea::horizontal().id_salt(("art_derived_recs", artist_name)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, (alb_title, tracks)) in recs.iter().enumerate() {
                                let cover = tracks.first().and_then(|t| t.cover_url.as_deref());
                                ui.push_id(("art_rec", i, alb_title), |ui| {
                                    ui.allocate_ui_with_layout(Vec2::new(146.0, 196.0), Layout::top_down(Align::LEFT), |ui| {
                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(146.0), Sense::click());
                                        let tex = if ui.is_rect_visible(r.expand(140.0)) {
                                            cover.and_then(|u| self.covers.get(ctx, u)).map(|(h, _)| h)
                                        } else {
                                            None
                                        };
                                        paint_rounded_cover(ui.painter(), r, 12.0, tex.as_ref(), pal.card, pal.text_secondary);
                                        ui.add_space(6.0);
                                        ui.set_max_width(146.0);
                                        ui.add(egui::Label::new(RichText::new(alb_title).strong().size(13.5)).truncate());
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("{} songs", tracks.len()))
                                                    .size(12.0)
                                                    .color(pal.text_secondary),
                                            )
                                            .truncate(),
                                        );
                                        if resp.clicked() {
                                            play_rec = Some(tracks.clone());
                                        }
                                    });
                                });
                                ui.add_space(12.0);
                            }
                        });
                    });
                    if let Some(trks) = play_rec {
                        self.player.play_queue(trks, 0);
                    }
                }
            }

            // Widescreen 16:9 Videos strip matching ArtistDetailView.tsx
            if !d.videos.is_empty() {
                ui.add_space(18.0);
                ui.label(RichText::new("Videos").strong().size(20.0));
                ui.add_space(8.0);
                let mut play_vid_idx: Option<usize> = None;
                egui::ScrollArea::horizontal().id_salt(("art_videos_169", artist_name)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (idx, v) in d.videos.iter().enumerate() {
                            ui.push_id(("art_vid_card", idx, &v.id), |ui| {
                                ui.allocate_ui_with_layout(Vec2::new(216.0, 170.0), Layout::top_down(Align::LEFT), |ui| {
                                    let (r, resp) = ui.allocate_exact_size(Vec2::new(216.0, 122.0), Sense::click());
                                    let tex = if ui.is_rect_visible(r.expand(140.0)) {
                                        v.cover_url
                                            .as_deref()
                                            .and_then(|u| self.covers.get(ctx, u))
                                            .map(|(h, _)| h)
                                    } else {
                                        None
                                    };
                                    paint_rounded_cover(ui.painter(), r, 12.0, tex.as_ref(), pal.card, pal.text_secondary);
                                    // Centered translucent play badge
                                    let alpha = if resp.hovered() { 185 } else { 125 };
                                    ui.painter().circle_filled(r.center(), 20.0, Color32::from_black_alpha(alpha));
                                    icons::paint(ui.painter(), Icon::Play, Pos2::new(r.center().x + 1.5, r.center().y), 16.0, Color32::WHITE);
                                    ui.add_space(6.0);
                                    ui.set_max_width(216.0);
                                    ui.add(egui::Label::new(RichText::new(&v.title).strong().size(13.0)).truncate());
                                    ui.add(egui::Label::new(RichText::new(&v.artist).size(11.5).color(pal.text_secondary)).truncate());
                                    if resp.clicked() {
                                        play_vid_idx = Some(idx);
                                    }
                                });
                            });
                            ui.add_space(12.0);
                        }
                    });
                });
                if let Some(idx) = play_vid_idx {
                    self.player.play_queue(d.videos.clone(), idx);
                }
            }

            // Full Songs catalog section + "Load more songs" pagination matching ArtistDetailView.tsx
            let (extra_songs, extra_token, extra_inited) = self
                .artist_extra_songs
                .lock()
                .unwrap()
                .get(&d.name)
                .cloned()
                .unwrap_or_else(|| (Vec::new(), None, false));
            let art_loading_more = *self.artist_loading_more.lock().unwrap();
            let top_ids: HashSet<&str> = d.top_songs.iter().map(|t| t.id.as_str()).collect();
            let catalog_songs: Vec<Track> = extra_songs
                .iter()
                .filter(|t| !top_ids.contains(t.id.as_str()))
                .cloned()
                .collect();

            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("More Songs").strong().size(20.0));
                if !catalog_songs.is_empty() {
                    ui.label(
                        RichText::new(format!("({})", catalog_songs.len()))
                            .size(13.0)
                            .color(pal.text_secondary),
                    );
                }
            });
            ui.add_space(6.0);
            for (idx, t) in catalog_songs.iter().enumerate() {
                self.draw_track_row(ui, ctx, snap, pal, now_s, "art_cat", t, &catalog_songs, idx, None);
            }
            if !self.player.offline_only() && (!extra_inited || extra_token.is_some()) {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if art_loading_more {
                        ui.spinner();
                        ui.label(RichText::new("Loading more songs...").size(12.5).color(pal.text_secondary));
                    } else if pill_btn(ui, i18n::tr(snap.settings.language.as_str(), "Load more songs"), false, pal).clicked() {
                        *self.artist_loading_more.lock().unwrap() = true;
                        let p = self.player.clone();
                        let map = self.artist_extra_songs.clone();
                        let flag = self.artist_loading_more.clone();
                        let aname = d.name.clone();
                        let tok = if extra_inited { extra_token.clone() } else { None };
                        let egui_ctx = ctx.clone();
                        self.player.runtime.spawn(async move {
                            let (more, next_tok) = p.youtube.search_artist_more_songs(&aname, tok.as_deref()).await;
                            {
                                let mut g = map.lock().unwrap();
                                if g.len() >= 4 && !g.contains_key(&aname) {
                                    if let Some(evict) = g.keys().next().cloned() {
                                        g.remove(&evict);
                                    }
                                }
                                let entry = g.entry(aname).or_insert_with(|| (Vec::new(), None, true));
                                for t in more {
                                    if !entry.0.iter().any(|e| e.id == t.id) {
                                        entry.0.push(t);
                                    }
                                }
                                entry.1 = next_tok;
                                entry.2 = true;
                            }
                            *flag.lock().unwrap() = false;
                            egui_ctx.request_repaint();
                        });
                    }
                });
            }
            ui.add_space(20.0);
        });
    }

    fn draw_library(&mut self, ui: &mut Ui, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette, now_s: f32) {
        let lang = snap.settings.language.as_str();
        ui.horizontal(|ui| {
            ui.label(RichText::new(i18n::tr(lang, "Library")).strong().size(28.0).color(pal.text_primary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_circle_btn(ui, "lib_new_pl", Icon::Plus, 36.0, 17.0, pal.card, pal.text_primary)
                    .on_hover_text("New Playlist")
                    .clicked()
                {
                    self.creating_playlist = !self.creating_playlist;
                }
                ui.add_space(4.0);
                if pill_btn(ui, "+ Folder", false, pal)
                    .on_hover_text("Import entire music folder (recursive)")
                    .clicked()
                {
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
                ui.add_space(4.0);
                if icon_circle_btn(ui, "lib_local_files", Icon::FolderPlus, 36.0, 17.0, pal.card, pal.text_primary)
                    .on_hover_text("Add Local Audio Files")
                    .clicked()
                {
                    let slot = self.pending_local_files.clone();
                    let egui_ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let files = run_win_open_audio_files();
                        if !files.is_empty() {
                            *slot.lock().unwrap() = Some(files);
                            egui_ctx.request_repaint();
                        }
                    });
                }
                ui.add_space(4.0);
                if icon_circle_btn(ui, "lib_import_pl", Icon::Upload, 36.0, 17.0, pal.card, pal.text_primary)
                    .on_hover_text("Import Playlist (YouTube, Spotify, FRFPL1, CSV)")
                    .clicked()
                {
                    self.import_playlist_open = true;
                }
            });
        });

        // Subtle Library overview summary strip
        let local_cnt = snap.tracks.iter().filter(|t| t.is_local.unwrap_or(false)).count();
        let lib_secs: u64 = snap.tracks.iter().map(|t| t.duration.max(0.0) as u64).sum();
        let mut overview_parts = vec![
            format!("{} songs", snap.tracks.len()),
            format!("{} playlists", snap.playlists.len()),
            format!("{} liked", snap.favorites.len()),
        ];
        if !snap.downloads.is_empty() {
            overview_parts.push(format!(
                "{} offline ({})",
                snap.downloads.len(),
                format_file_size(snap.offline_bytes)
            ));
        }
        if local_cnt > 0 {
            overview_parts.push(format!("{local_cnt} local"));
        }
        if lib_secs > 0 {
            overview_parts.push(format_duration_words(lib_secs));
        }
        ui.label(
            RichText::new(overview_parts.join(" · "))
                .size(12.0)
                .color(pal.text_secondary),
        );

        if self.creating_playlist {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.new_playlist_name)
                        .hint_text("Enter new playlist title...")
                        .desired_width(240.0),
                );
                if (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || pill_btn(ui, "Create", true, pal).clicked()
                {
                    let name = self.new_playlist_name.trim().to_string();
                    if !name.is_empty() {
                        self.player.create_playlist(&name);
                    }
                    self.new_playlist_name.clear();
                    self.creating_playlist = false;
                }
            });
        }

        ui.add_space(12.0);
        // Tabs: Songs | Playlists | Albums | Artists | History | Discover
        let offline_only = self.player.offline_only();
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (LibraryTab::Songs, "Songs"),
                (LibraryTab::Playlists, "Playlists"),
                (LibraryTab::Albums, "Albums"),
                (LibraryTab::Artists, "Artists"),
                (LibraryTab::History, "History"),
                (LibraryTab::Discover, "Discover"),
            ] {
                let active = self.lib_tab == tab;
                let disp = i18n::tr(lang, label);
                let tab_w = (disp.chars().count() as f32 * 8.2 + 24.0).clamp(74.0, 120.0);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(tab_w, 32.0), Sense::click());
                ui.painter().text(
                    Pos2::new(rect.center().x, rect.center().y - 2.0),
                    egui::Align2::CENTER_CENTER,
                    disp,
                    egui::FontId::proportional(15.0),
                    if active { pal.text_primary } else { pal.text_secondary },
                );
                if active {
                    ui.painter().line_segment(
                        [Pos2::new(rect.left() + 8.0, rect.bottom() - 1.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 1.0)],
                        Stroke::new(2.0_f32, pal.highlight),
                    );
                }
                if resp.clicked() {
                    self.lib_tab = tab;
                }
                ui.add_space(6.0);
            }
        });
        ui.separator();

        // Meta Row matching LibraryView.tsx:352-375 ({N} items + Sort A-Z | Downloads + Search)
        let meta_count = match self.lib_tab {
            LibraryTab::Songs => snap
                .tracks
                .iter()
                .filter(|t| !offline_only || self.player.is_song_available_offline(t))
                .count(),
            LibraryTab::Playlists => snap.playlists.len() + 4,
            LibraryTab::Albums => {
                let mut s = HashSet::new();
                for t in snap.track_store.values() {
                    if !t.album.trim().is_empty()
                        && (!offline_only || self.player.is_song_available_offline(t))
                    {
                        s.insert(&t.album);
                    }
                }
                s.len()
            }
            LibraryTab::Artists => {
                let mut s = HashSet::new();
                for t in snap.track_store.values() {
                    let trimmed = t.artist.trim();
                    if !trimmed.is_empty()
                        && !snap.hidden_artists.iter().any(|h| h.eq_ignore_ascii_case(trimmed))
                        && (!offline_only || self.player.is_song_available_offline(t))
                    {
                        s.insert(trimmed.to_ascii_lowercase());
                    }
                }
                s.len()
            }
            LibraryTab::History => self.player.play_history().len(),
            LibraryTab::Discover => {
                if offline_only { 0 } else { DISCOVER_QUERIES.len() }
            }
        };
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{meta_count} items")).size(13.0).color(pal.text_secondary));
            let az_active = self.library_sort == LibrarySort::TitleAZ;
            if icon_btn(
                ui,
                "lib_meta_sort",
                Icon::SortAZ,
                28.0,
                16.0,
                if az_active { pal.highlight } else { pal.text_secondary },
                pal.card,
            )
            .on_hover_text("Sort A-Z")
            .clicked()
            {
                self.library_sort = if az_active { LibrarySort::Default } else { LibrarySort::TitleAZ };
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "lib_meta_search", Icon::Search, 28.0, 16.0, pal.text_secondary, pal.card)
                    .on_hover_text("Search")
                    .clicked()
                {
                    self.nav = NavSection::Search;
                    self.collection = None;
                    self.active_artist = None;
                }
                ui.add_space(4.0);
                if icon_btn(ui, "lib_meta_dl", Icon::Download, 28.0, 16.0, pal.text_secondary, pal.card)
                    .on_hover_text("Downloads")
                    .clicked()
                {
                    self.collection = Some(CollectionKind::Downloads);
                    self.coll_filter.clear();
                    self.coll_search_open = false;
                }
                if self.lib_tab != LibraryTab::Discover {
                    ui.add_space(8.0);
                    if !self.lib_filter.is_empty()
                        && icon_btn(ui, "lib_filter_clr", Icon::Close, 22.0, 12.0, pal.text_secondary, pal.card)
                            .on_hover_text("Clear filter")
                            .clicked()
                    {
                        self.lib_filter.clear();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.lib_filter)
                            .hint_text("Filter library...")
                            .desired_width(155.0),
                    );
                }
            });
        });
        let lib_q = self.lib_filter.trim().to_ascii_lowercase();
        ui.add_space(8.0);

        egui::ScrollArea::vertical().id_salt("library_main_scroll").show(ui, |ui| match self.lib_tab {
            LibraryTab::Playlists => {
                let avail = ui.available_width().max(320.0);
                let cols = if avail > 760.0 { 4 } else if avail > 540.0 { 3 } else { 2 };
                let gap = 18.0;
                let tile_w = ((avail - gap * (cols - 1) as f32 - 14.0) / cols as f32).floor().clamp(120.0, 220.0);

                // Built-in 4 tiles matching LibraryView.tsx:431-458 (Recently Played, Favorites, Cached/Offline, Downloads)
                let builtin_cards: Vec<(String, String, Icon, Color32, CollectionKind)> = vec![
                    (i18n::tr(lang, "Recently Played").into(), format!("{} songs", snap.recently_played.len()), Icon::History, pal.text_primary, CollectionKind::Recent),
                    (i18n::tr(lang, "Favorites").into(), format!("{} liked songs", snap.favorites.len()), Icon::Heart { filled: true }, pal.highlight, CollectionKind::Favorites),
                    ("Cached/Offline".into(), format!("{} offline ({:.1} MB)", snap.downloads.len(), snap.offline_bytes as f64 / (1024.0 * 1024.0)), Icon::Plane, pal.text_primary, CollectionKind::Downloads),
                    (i18n::tr(lang, "Downloads").into(), format!("{} songs", snap.downloads.len()), Icon::Download, pal.text_primary, CollectionKind::Downloads),
                ];

                for row in builtin_cards.chunks(cols) {
                    ui.horizontal(|ui| {
                        for (i, (title, sub, ico, ico_col, kind)) in row.iter().enumerate() {
                            ui.push_id(("lib_builtin", title, i), |ui| {
                                ui.allocate_ui_with_layout(Vec2::new(tile_w, tile_w + 46.0), Layout::top_down(Align::LEFT), |ui| {
                                    let (sq, resp) = ui.allocate_exact_size(Vec2::splat(tile_w), Sense::click());
                                    ui.painter().rect_filled(sq, CornerRadius::same(16), pal.card);
                                    icons::paint(ui.painter(), *ico, sq.center(), tile_w * 0.32, *ico_col);
                                    if resp.hovered() {
                                        ui.painter().rect_stroke(sq, CornerRadius::same(16), Stroke::new(1.5_f32, with_alpha(pal.highlight, 180)), egui::StrokeKind::Inside);
                                    }
                                    ui.add_space(8.0);
                                    ui.set_max_width(tile_w);
                                    ui.add(egui::Label::new(RichText::new(title).strong().size(14.5)).truncate());
                                    ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(pal.text_secondary)).truncate());
                                    if resp.clicked() {
                                        self.collection = Some(kind.clone());
                                        self.coll_filter.clear();
                                        self.coll_search_open = false;
                                    }
                                });
                            });
                            if i + 1 < row.len() {
                                ui.add_space(gap);
                            }
                        }
                    });
                    ui.add_space(16.0);
                }

                // Separate User Playlists Grid below (matching LibraryView.tsx)
                if !snap.playlists.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(i18n::tr(lang, "YOUR PLAYLISTS")).size(12.0).strong().color(pal.text_secondary));
                    ui.add_space(10.0);
                    let mut user_pls = snap.playlists.clone();
                    if !lib_q.is_empty() {
                        user_pls.retain(|p| {
                            p.name.to_ascii_lowercase().contains(&lib_q)
                                || p.description
                                    .as_deref()
                                    .unwrap_or("")
                                    .to_ascii_lowercase()
                                    .contains(&lib_q)
                        });
                    }
                    if self.library_sort == LibrarySort::TitleAZ {
                        user_pls.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
                    }
                    // Always float pinned playlists to the top while preserving relative order
                    user_pls.sort_by_key(|p| {
                        snap.pinned_playlists
                            .iter()
                            .position(|x| x == &p.id)
                            .unwrap_or(usize::MAX)
                    });
                    for row in user_pls.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (i, pl) in row.iter().enumerate() {
                                let is_pinned = snap.pinned_playlists.iter().any(|x| x == &pl.id);
                                let cover = pl
                                    .cover_url
                                    .as_deref()
                                    .or_else(|| pl.track_ids.first().and_then(|id| snap.track_store.get(id)).and_then(|t| t.cover_url.as_deref()))
                                    .and_then(|u| self.covers.get(ctx, u))
                                    .map(|(t, _)| t);
                                ui.push_id(("lib_pl", &pl.id, i), |ui| {
                                    ui.allocate_ui_with_layout(Vec2::new(tile_w, tile_w + 46.0), Layout::top_down(Align::LEFT), |ui| {
                                        let (sq, resp) = ui.allocate_exact_size(Vec2::splat(tile_w), Sense::click());
                                        if let Some(ref tex) = cover {
                                            paint_rounded_cover(ui.painter(), sq, 16.0, Some(tex), pal.card, pal.text_secondary);
                                        } else {
                                            ui.painter().rect_filled(sq, CornerRadius::same(16), pal.card);
                                            icons::paint(ui.painter(), Icon::Disc, sq.center(), tile_w * 0.30, pal.text_primary);
                                        }
                                        if is_pinned {
                                            let badge = Rect::from_min_size(sq.left_top() + Vec2::splat(8.0), Vec2::new(52.0, 20.0));
                                            ui.painter().rect_filled(badge, CornerRadius::same(10), Color32::from_black_alpha(180));
                                            ui.painter().text(badge.center(), egui::Align2::CENTER_CENTER, "★ Pin", egui::FontId::proportional(10.5), pal.on_dark());
                                        }
                                        if resp.hovered() {
                                            ui.painter().rect_stroke(sq, CornerRadius::same(16), Stroke::new(1.5_f32, with_alpha(pal.highlight, 180)), egui::StrokeKind::Inside);
                                        }
                                        ui.add_space(8.0);
                                        ui.set_max_width(tile_w);
                                        ui.add(egui::Label::new(RichText::new(&pl.name).strong().size(14.5)).truncate());
                                        ui.add(egui::Label::new(RichText::new(format!("{} songs", pl.track_ids.len())).size(12.0).color(pal.text_secondary)).truncate());
                                        if resp.clicked() {
                                            self.open_playlist_collection(&pl.id);
                                        }
                                        if resp.secondary_clicked() {
                                            self.extra.playlist_menu_id = Some(pl.id.clone());
                                        }
                                    });
                                });
                                if i + 1 < row.len() {
                                    ui.add_space(gap);
                                }
                            }
                        });
                        ui.add_space(16.0);
                    }
                }
            }
            LibraryTab::Songs => {
                let mut list: Vec<Track> = snap
                    .tracks
                    .iter()
                    .filter(|t| !offline_only || self.player.is_song_available_offline(t))
                    .cloned()
                    .collect();
                match self.library_sort {
                    LibrarySort::Default => {}
                    LibrarySort::TitleAZ => list.sort_by(|a, b| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase())),
                    LibrarySort::ArtistAZ => list.sort_by(|a, b| a.artist.to_ascii_lowercase().cmp(&b.artist.to_ascii_lowercase())),
                    LibrarySort::DurationDesc => list.sort_by(|a, b| b.duration.total_cmp(&a.duration)),
                    LibrarySort::MostPlayed => list.sort_by(|a, b| {
                        let ca = snap.play_counts.get(&a.id).copied().unwrap_or(0);
                        let cb = snap.play_counts.get(&b.id).copied().unwrap_or(0);
                        cb.cmp(&ca)
                    }),
                }
                let active_q = lib_q.clone();
                if !active_q.is_empty() {
                    list.retain(|t| {
                        t.title.to_ascii_lowercase().contains(&active_q)
                            || t.artist.to_ascii_lowercase().contains(&active_q)
                            || t.album.to_ascii_lowercase().contains(&active_q)
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if !list.is_empty() && accent_circle_btn(ui, "songs_play_all", Icon::Play, 36.0, pal).clicked() {
                        self.player.play_queue(list.clone(), 0);
                    }
                    if icon_btn(ui, "songs_shuf", Icon::Shuffle, 32.0, 17.0, if snap.is_shuffle && !snap.is_smart_shuffle { pal.highlight } else { pal.text_primary }, pal.card).clicked() {
                        if (!snap.is_shuffle || snap.is_smart_shuffle) && !list.is_empty() {
                            self.player.play_shuffled(list.clone());
                        } else {
                            self.player.toggle_shuffle();
                        }
                    }
                    for (mode, lbl) in [
                        (LibrarySort::Default, "Added"),
                        (LibrarySort::TitleAZ, "Title"),
                        (LibrarySort::ArtistAZ, "Artist"),
                        (LibrarySort::DurationDesc, "Length"),
                        (LibrarySort::MostPlayed, "Plays"),
                    ] {
                        if pill_btn(ui, lbl, self.library_sort == mode, pal).clicked() {
                            self.library_sort = mode;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.coll_filter).hint_text("Filter songs...").desired_width(170.0));
                    });
                });
                ui.add_space(8.0);
                for (idx, t) in list.iter().enumerate() {
                    self.draw_track_row(ui, ctx, snap, pal, now_s, "lib_songs", t, &list, idx, None);
                }
            }
            LibraryTab::Albums => {
                let mut albums: BTreeMap<String, Vec<Track>> = BTreeMap::new();
                for t in snap.track_store.values() {
                    if !t.album.trim().is_empty()
                        && (!offline_only || self.player.is_song_available_offline(t))
                    {
                        albums.entry(t.album.clone()).or_default().push(t.clone());
                    }
                }
                let mut album_list: Vec<(String, Vec<Track>)> = albums.into_iter().collect();
                if !lib_q.is_empty() {
                    album_list.retain(|(name, trks)| {
                        name.to_ascii_lowercase().contains(&lib_q)
                            || trks.iter().any(|t| t.artist.to_ascii_lowercase().contains(&lib_q))
                    });
                }
                if album_list.is_empty() {
                    ui.label(RichText::new("No albums in your library yet.").color(pal.text_secondary));
                } else {
                    let avail = ui.available_width().max(320.0);
                    let cols = if avail > 760.0 { 4 } else if avail > 520.0 { 3 } else { 2 };
                    let gap = 16.0;
                    let tile_w = ((avail - gap * (cols - 1) as f32 - 14.0) / cols as f32).floor().clamp(120.0, 210.0);
                    for row in album_list.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (ci, (name, tracks)) in row.iter().enumerate() {
                                let cover_url = tracks.first().and_then(|t| t.cover_url.as_deref());
                                ui.push_id(("alb_tile", name), |ui| {
                                    ui.allocate_ui_with_layout(Vec2::new(tile_w, tile_w + 46.0), Layout::top_down(Align::LEFT), |ui| {
                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(tile_w), Sense::click());
                                        let cover = if ui.is_rect_visible(r.expand(160.0)) {
                                            cover_url.and_then(|u| self.covers.get(ctx, u)).map(|(h, _)| h)
                                        } else {
                                            None
                                        };
                                        paint_rounded_cover(ui.painter(), r, 14.0, cover.as_ref(), pal.card, pal.text_secondary);
                                        ui.add_space(6.0);
                                        ui.set_max_width(tile_w);
                                        ui.add(egui::Label::new(RichText::new(name).strong().size(13.5)).truncate());
                                        ui.add(egui::Label::new(RichText::new(format!("{} · {} songs", tracks[0].artist, tracks.len())).size(11.5).color(pal.text_secondary)).truncate());
                                        if resp.clicked() {
                                            self.open_album_collection(name, snap);
                                        }
                                    });
                                });
                                if ci + 1 < row.len() {
                                    ui.add_space(gap);
                                }
                            }
                        });
                        ui.add_space(14.0);
                    }
                }
            }
            LibraryTab::Artists => {
                // Group case-insensitively and sort each artist's tracks deterministically
                // so HashMap iteration order never makes artist thumbnails swap or flicker.
                let mut artists: BTreeMap<String, (String, Vec<Track>)> = BTreeMap::new();
                for t in snap.track_store.values() {
                    let trimmed = t.artist.trim();
                    if !trimmed.is_empty()
                        && !snap.hidden_artists.iter().any(|h| h.eq_ignore_ascii_case(trimmed))
                        && (!offline_only || self.player.is_song_available_offline(t))
                    {
                        let key = trimmed.to_ascii_lowercase();
                        let entry = artists
                            .entry(key)
                            .or_insert_with(|| (trimmed.to_string(), Vec::new()));
                        entry.1.push(t.clone());
                    }
                }
                let mut artist_list: Vec<(String, Vec<Track>)> = artists
                    .into_values()
                    .map(|(name, mut ts)| {
                        ts.sort_by(|a, b| {
                            let ha = a.cover_url.as_deref().is_some_and(|u| !u.is_empty());
                            let hb = b.cover_url.as_deref().is_some_and(|u| !u.is_empty());
                            hb.cmp(&ha).then_with(|| a.id.cmp(&b.id))
                        });
                        (name, ts)
                    })
                    .collect();
                if !lib_q.is_empty() {
                    artist_list.retain(|(name, _)| name.to_ascii_lowercase().contains(&lib_q));
                }
                // Float followed artists to the top with a stable alphabetical tie-breaker
                artist_list.sort_by(|(na, _), (nb, _)| {
                    let ra = snap
                        .followed_artists
                        .iter()
                        .position(|a| a.name.eq_ignore_ascii_case(na))
                        .unwrap_or(usize::MAX);
                    let rb = snap
                        .followed_artists
                        .iter()
                        .position(|a| a.name.eq_ignore_ascii_case(nb))
                        .unwrap_or(usize::MAX);
                    ra.cmp(&rb)
                        .then_with(|| na.to_ascii_lowercase().cmp(&nb.to_ascii_lowercase()))
                });
                if artist_list.is_empty() {
                    ui.label(RichText::new("No artists yet").color(pal.text_secondary));
                } else {
                    let avail = ui.available_width().max(320.0);
                    let cols = if avail > 760.0 { 4 } else if avail > 520.0 { 3 } else { 2 };
                    let gap = 16.0;
                    let tile_w = ((avail - gap * (cols - 1) as f32 - 14.0) / cols as f32).floor().clamp(120.0, 200.0);
                    let mut open_art: Option<String> = None;
                    let mut hide_art: Option<String> = None;
                    for row in artist_list.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (ci, (name, tracks)) in row.iter().enumerate() {
                                let cover_url = snap
                                    .followed_artists
                                    .iter()
                                    .find(|a| a.name.eq_ignore_ascii_case(name))
                                    .and_then(|a| a.photo.as_deref())
                                    .filter(|u| !u.is_empty())
                                    .or_else(|| tracks.first().and_then(|t| t.cover_url.as_deref()));
                                ui.push_id(("art_tile", name.to_ascii_lowercase()), |ui| {
                                    ui.allocate_ui_with_layout(Vec2::new(tile_w, tile_w + 46.0), Layout::top_down(Align::Center), |ui| {
                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(tile_w), Sense::click());
                                        let cover = if ui.is_rect_visible(r) {
                                            cover_url.and_then(|u| self.covers.get(ctx, u)).map(|(h, _)| h)
                                        } else {
                                            None
                                        };
                                        paint_rounded_cover(ui.painter(), r, tile_w * 0.5, cover.as_ref(), pal.card, pal.text_secondary);
                                        if snap.followed_artists.iter().any(|a| a.name.eq_ignore_ascii_case(name)) {
                                            let star_c = Pos2::new(r.left() + 16.0, r.top() + 16.0);
                                            ui.painter().circle_filled(star_c, 11.0, Color32::from_black_alpha(185));
                                            ui.painter().text(star_c, egui::Align2::CENTER_CENTER, "★", egui::FontId::proportional(11.5), pal.on_dark());
                                        }
                                        // Top-right Hide Artist X button (matching LibraryView.tsx:525-536)
                                        let del_c = Pos2::new(r.right() - 14.0, r.top() + 14.0);
                                        let del_r = Rect::from_center_size(del_c, Vec2::splat(24.0));
                                        let del_resp = ui.interact(del_r, Id::new(("art_hide", name)), Sense::click());
                                        if resp.hovered() || del_resp.hovered() {
                                            ui.painter().circle_filled(del_c, 12.0, pal.card);
                                            ui.painter().circle_stroke(del_c, 12.0, Stroke::new(1.0_f32, pal.border));
                                            icons::paint(ui.painter(), Icon::Close, del_c, 11.0, if del_resp.hovered() { Color32::from_rgb(251, 113, 133) } else { pal.text_secondary });
                                        }
                                        if del_resp.on_hover_text("Remove artist").clicked() {
                                            hide_art = Some(name.clone());
                                        } else if resp.clicked() {
                                            open_art = Some(name.clone());
                                        }
                                        ui.add_space(6.0);
                                        ui.set_max_width(tile_w);
                                        ui.add(egui::Label::new(RichText::new(name).strong().size(13.5)).truncate());
                                        ui.add(egui::Label::new(RichText::new(format!("{} songs", tracks.len())).size(11.5).color(pal.text_secondary)).truncate());
                                    });
                                });
                                if ci + 1 < row.len() {
                                    ui.add_space(gap);
                                }
                            }
                        });
                        ui.add_space(14.0);
                    }
                    if let Some(name) = hide_art {
                        self.player.hide_artist(&name);
                        self.show_toast(format!("Removed {name} from Artists (restore in Settings > Content)"), now_s as f64);
                    } else if let Some(name) = open_art {
                        self.open_artist(&name, ctx);
                        return;
                    }
                }
            }
            LibraryTab::History => {
                let (today_raw, yesterday_raw, earlier_raw) = self.player.play_history_grouped();
                let total_any = !today_raw.is_empty() || !yesterday_raw.is_empty() || !earlier_raw.is_empty();
                let now_unix = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let utc_off = local_utc_offset_secs();

                let resolve_entry_track = |e: &PlayHistoryEntry| -> Track {
                    if let Some(existing) = snap.track_store.get(&e.song_id) {
                        existing.clone()
                    } else {
                        let yt_id = extract_history_youtube_id(&e.song_id);
                        Track {
                            id: e.song_id.clone(),
                            title: e.title.clone(),
                            artist: e.artist.clone(),
                            album: String::new(),
                            duration: e.duration,
                            url: String::new(),
                            cover_url: e.thumbnail.clone(),
                            is_local: Some(yt_id.is_none()),
                            is_you_tube: Some(yt_id.is_some()),
                            youtube_id: yt_id,
                            genre: None,
                            added_at: e.played_at_secs * 1000,
                        }
                    }
                };

                let filter_bucket = |raw: Vec<PlayHistoryEntry>| -> Vec<(PlayHistoryEntry, Track)> {
                    raw.into_iter()
                        .filter_map(|e| {
                            if !lib_q.is_empty()
                                && !e.title.to_ascii_lowercase().contains(&lib_q)
                                && !e.artist.to_ascii_lowercase().contains(&lib_q)
                            {
                                return None;
                            }
                            let trk = resolve_entry_track(&e);
                            if offline_only && !self.player.is_song_available_offline(&trk) {
                                return None;
                            }
                            Some((e, trk))
                        })
                        .collect()
                };

                let today = filter_bucket(today_raw);
                let yesterday = filter_bucket(yesterday_raw);
                let earlier = filter_bucket(earlier_raw);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Play History Timeline")
                            .strong()
                            .size(16.0)
                            .color(pal.text_primary),
                    );
                    if total_any {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if pill_btn(ui, "Clear History", false, pal).clicked() {
                                self.player.clear_play_history();
                                self.show_toast("Cleared play history timeline.", now_s as f64);
                            }
                        });
                    }
                });
                ui.add_space(10.0);

                if today.is_empty() && yesterday.is_empty() && earlier.is_empty() {
                    ui.add_space(18.0);
                    ui.label(
                        RichText::new(if offline_only {
                            "No offline play history yet."
                        } else {
                            "No play history yet. Songs you listen to will appear here chronologically."
                        })
                        .size(13.0)
                        .color(pal.text_secondary),
                    );
                } else {
                    let sections: [(u8, &str, Vec<(PlayHistoryEntry, Track)>); 3] = [
                        (0, i18n::tr(lang, "Today"), today),
                        (1, i18n::tr(lang, "Yesterday"), yesterday),
                        (2, i18n::tr(lang, "Earlier"), earlier),
                    ];
                    for (bucket, header_lbl, items) in sections {
                        if items.is_empty() {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            let (dot_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 18.0), Sense::hover());
                            ui.painter().circle_filled(dot_r.center(), 3.5, pal.highlight);
                            ui.label(
                                RichText::new(header_lbl)
                                    .strong()
                                    .size(14.0)
                                    .color(pal.text_primary),
                            );
                            ui.label(
                                RichText::new(format!("({})", items.len()))
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.add_space(6.0);

                        let bucket_tracks: Vec<Track> = items.iter().map(|(_, t)| t.clone()).collect();
                        for (idx, (entry, trk)) in items.iter().enumerate() {
                            let is_cur = snap.current_track.as_ref().is_some_and(|c| c.id == trk.id);
                            let stamp = format_history_timestamp(entry.played_at_secs, now_unix, utc_off, bucket);
                            ui.push_id(("hist_row", bucket, idx, &entry.song_id, entry.played_at_secs), |ui| {
                                let rw = ui.available_width().max(240.0);
                                let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, 52.0), Sense::click());
                                if !ui.is_rect_visible(r.expand(220.0)) {
                                    return;
                                }
                                if is_cur {
                                    ui.painter().rect_filled(r, CornerRadius::same(10), with_alpha(pal.highlight, 22));
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(r, CornerRadius::same(10), with_alpha(pal.card, 200));
                                }
                                let art_r = Rect::from_min_size(r.left_top() + Vec2::new(8.0, 6.0), Vec2::splat(40.0));
                                let tex = trk
                                    .cover_url
                                    .as_deref()
                                    .or(entry.thumbnail.as_deref())
                                    .and_then(|u| self.covers.get(ctx, u))
                                    .map(|(h, _)| h);
                                paint_rounded_cover(ui.painter(), art_r, 8.0, tex.as_ref(), pal.card, pal.text_secondary);
                                if is_cur && snap.is_playing {
                                    ui.painter().rect_filled(art_r, CornerRadius::same(8), Color32::from_black_alpha(135));
                                    paint_eq_bars(ui.painter(), art_r.center(), pal.on_dark(), now_s);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(art_r, CornerRadius::same(8), Color32::from_black_alpha(115));
                                    icons::paint(ui.painter(), Icon::Play, art_r.center(), 15.0, Color32::WHITE);
                                }

                                let stamp_w = paint_small_pill(
                                    ui.painter(),
                                    Pos2::new(r.right() - 10.0, r.center().y),
                                    &stamp,
                                    pal.surface,
                                    with_alpha(pal.border, 150),
                                    pal.text_secondary,
                                );

                                let t_left = art_r.right() + 12.0;
                                let t_w = (r.right() - stamp_w - 22.0 - t_left).max(60.0);
                                let t_col = if is_cur { pal.highlight } else { pal.text_primary };
                                let tg = elided_galley(ui.painter(), entry.title.clone(), 14.0, t_col, t_w, 1);
                                let sub = if entry.duration > 0.5 {
                                    format!("{} · {}", entry.artist, format_time(entry.duration))
                                } else {
                                    entry.artist.clone()
                                };
                                let ag = elided_galley(ui.painter(), sub, 11.5, pal.text_secondary, t_w, 1);
                                let t_clip = Rect::from_min_size(Pos2::new(t_left, r.top() + 8.0), Vec2::new(t_w, 19.0));
                                let a_clip = Rect::from_min_size(Pos2::new(t_left, r.top() + 28.0), Vec2::new(t_w, 16.0));
                                ui.painter().with_clip_rect(t_clip).galley(t_clip.left_top(), tg, t_col);
                                ui.painter().with_clip_rect(a_clip).galley(a_clip.left_top(), ag, pal.text_secondary);

                                if resp.clicked() {
                                    self.player.play_queue(bucket_tracks.clone(), idx);
                                }
                                if resp.secondary_clicked() {
                                    self.open_context_menu(
                                        ctx,
                                        resp.rect.center(),
                                        ContextMenuTarget::Track {
                                            track: trk.clone(),
                                            list: bucket_tracks.clone(),
                                            idx,
                                            playlist_id: None,
                                        },
                                    );
                                }
                            });
                            ui.add_space(2.0);
                        }
                        ui.add_space(14.0);
                    }
                }
            }
            LibraryTab::Discover => {
                if offline_only {
                    egui::Frame::NONE
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(16.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Discover needs an internet connection. Turn off Offline Mode to explore new tracks.")
                                        .size(13.0)
                                        .color(pal.text_secondary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if pill_btn(ui, "Go Online", true, pal).clicked() {
                                        self.player.set_offline_only(false);
                                    }
                                });
                            });
                        });
                    return;
                }
                // Auto-load live Discover song feed on first visit (matching LibraryView.tsx:116-125 & 558-608)
                let disc_list = self.discover_tracks.lock().unwrap().clone();
                let disc_busy = *self.discover_loading.lock().unwrap();
                if disc_list.is_empty() && !disc_busy {
                    *self.discover_loading.lock().unwrap() = true;
                    let q = DISCOVER_QUERIES[0].to_string();
                    self.discover_query_idx = 1;
                    let p = self.player.clone();
                    let slot = self.discover_tracks.clone();
                    let busy = self.discover_loading.clone();
                    let egui_ctx = ctx.clone();
                    self.player.runtime.spawn(async move {
                        let hits = p.youtube.search_songs(&q).await;
                        *slot.lock().unwrap() = hits;
                        *busy.lock().unwrap() = false;
                        egui_ctx.request_repaint();
                    });
                }

                let mut picked_q = None;
                ui.horizontal_wrapped(|ui| {
                    for &q in DISCOVER_QUERIES {
                        if pill_btn(ui, q, false, pal).clicked() {
                            picked_q = Some(q.to_string());
                        }
                    }
                });
                if let Some(q) = picked_q {
                    self.trigger_search(&q, ctx);
                    return;
                }
                ui.add_space(12.0);
                if disc_busy && disc_list.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Finding new songs...").size(13.0).color(pal.text_secondary));
                    });
                } else {
                    for (idx, t) in disc_list.iter().enumerate() {
                        self.draw_track_row(ui, ctx, snap, pal, now_s, "lib_disc", t, &disc_list, idx, None);
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if disc_busy {
                            ui.spinner();
                            ui.label(RichText::new("Loading more songs...").size(12.5).color(pal.text_secondary));
                        } else if self.discover_query_idx < DISCOVER_QUERIES.len() {
                            if pill_btn(ui, "Load more songs", false, pal).clicked() {
                                let q = DISCOVER_QUERIES[self.discover_query_idx].to_string();
                                self.discover_query_idx += 1;
                                *self.discover_loading.lock().unwrap() = true;
                                let p = self.player.clone();
                                let slot = self.discover_tracks.clone();
                                let busy = self.discover_loading.clone();
                                let egui_ctx = ctx.clone();
                                self.player.runtime.spawn(async move {
                                    let hits = p.youtube.search_songs(&q).await;
                                    let mut g = slot.lock().unwrap();
                                    for h in hits {
                                        if !g.iter().any(|x| x.id == h.id) {
                                            g.push(h);
                                        }
                                    }
                                    *busy.lock().unwrap() = false;
                                    egui_ctx.request_repaint();
                                });
                            }
                        } else if !disc_list.is_empty() {
                            ui.label(RichText::new("No more results").size(12.5).color(pal.text_secondary));
                        }
                    });
                }
            }
        });
        ui.add_space(10.0);
        ui.label(
            RichText::new(format!(
                "{} songs saved offline • {} favorites",
                snap.downloads.len(),
                snap.favorites.len()
            ))
            .size(11.5)
            .color(pal.text_secondary),
        );
    }

    fn draw_collection_view(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        now_s: f32,
        kind: &CollectionKind,
    ) {
        let mut can_reorder = false;
        let mut custom_cover_opt: Option<String> = None;
        let mut pl_desc_opt: Option<String> = None;
        let (title, subtitle, raw_list, pid_opt, use_hero): (String, String, Vec<Track>, Option<String>, bool) = match kind {
            CollectionKind::Favorites => {
                let list: Vec<Track> = snap.favorites.iter().filter_map(|id| snap.track_store.get(id).cloned()).collect();
                ("Favorites".into(), format!("{} liked songs", list.len()), list, None, true)
            }
            CollectionKind::Downloads => {
                let list: Vec<Track> = snap.downloads.iter().filter_map(|id| snap.track_store.get(id).cloned()).collect();
                let mb = snap.offline_bytes as f64 / (1024.0 * 1024.0);
                ("Downloads".into(), format!("{} offline tracks · {mb:.1} MB", list.len()), list, None, true)
            }
            CollectionKind::Recent => ("Recently Played".into(), format!("{} tracks", snap.recently_played.len()), snap.recently_played.clone(), None, false),
            CollectionKind::Playlist(pid) => {
                let Some(pl) = snap.playlists.iter().find(|p| &p.id == pid) else {
                    self.collection = None;
                    return;
                };
                can_reorder = true;
                custom_cover_opt = pl.cover_url.clone();
                pl_desc_opt = pl.description.clone();
                let list: Vec<Track> = pl.track_ids.iter().filter_map(|id| snap.track_store.get(id).cloned()).collect();
                (pl.name.clone(), format!("Playlist · {} songs", list.len()), list, Some(pl.id.clone()), false)
            }
            CollectionKind::Album(name) => {
                let list: Vec<Track> = snap.track_store.values().filter(|t| &t.album == name).cloned().collect();
                (name.clone(), format!("Album · {} songs", list.len()), list, None, false)
            }
            CollectionKind::ArtistLocal(name) => {
                let list: Vec<Track> = snap.track_store.values().filter(|t| &t.artist == name).cloned().collect();
                (name.clone(), format!("Artist · {} songs", list.len()), list, None, false)
            }
            CollectionKind::Remote { title, subtitle, browse_id } => {
                let list = self.remote_tracks.lock().unwrap().get(browse_id).cloned().unwrap_or_default();
                (title.clone(), subtitle.clone(), list, None, false)
            }
            CollectionKind::Mix { title, subtitle, tracks } => {
                (title.clone(), format!("Made for you · {subtitle}"), tracks.clone(), None, false)
            }
        };

        let offline_only = self.player.offline_only();
        let lang = snap.settings.language.as_str();
        let is_mix_view = matches!(kind, CollectionKind::Mix { .. });
        let mut list = raw_list.clone();
        if offline_only {
            list.retain(|t| self.player.is_song_available_offline(t));
        }
        self.coll_sort.apply(&mut list);
        if !self.coll_filter.trim().is_empty() {
            let q = self.coll_filter.trim().to_ascii_lowercase();
            list.retain(|t| t.title.to_ascii_lowercase().contains(&q) || t.artist.to_ascii_lowercase().contains(&q));
        }

        let total_secs: u64 = raw_list.iter().map(|t| t.duration.max(0.0) as u64).sum();
        let fetchable_count = raw_list
            .iter()
            .filter(|t| !t.is_local.unwrap_or(false) && t.youtube_id.is_some())
            .count();
        let already_downloaded = fetchable_count > 0
            && raw_list
                .iter()
                .filter(|t| !t.is_local.unwrap_or(false) && t.youtube_id.is_some())
                .all(|t| snap.downloads.iter().any(|id| id == &t.id));

        let is_remote_loading = matches!(kind, CollectionKind::Remote { .. }) && *self.remote_loading.lock().unwrap();
        let is_downloads_view = matches!(kind, CollectionKind::Downloads);
        let active_dls = if is_downloads_view {
            self.player.active_downloads()
        } else {
            Vec::new()
        };
        let failed_dls = if is_downloads_view {
            self.player.failed_downloads()
        } else {
            Vec::new()
        };
        let dl_paused = is_downloads_view && self.player.downloads_paused();

        let cover_src = custom_cover_opt
            .as_deref()
            .or_else(|| raw_list.first().and_then(|t| t.cover_url.as_deref()));
        let cover_info = cover_src.and_then(|u| self.covers.get_large(ctx, u));
        let cover_tex = cover_info.as_ref().map(|(h, _)| h.clone());
        let cover_art_pal = cover_info.as_ref().map(|(_, ap)| *ap);

        let mut close_collection = false;

        egui::ScrollArea::vertical().id_salt(("coll_scroll", &title)).show(ui, |ui| {
            // 1. HERO BANNER (matching PlaylistHero.tsx for Favorites/Downloads & PlaylistDetailView.tsx for Playlists/Albums/Recent)
            let hero_w = ui.available_width().max(260.0);
            if use_hero {
                let (hr, _) = ui.allocate_exact_size(Vec2::new(hero_w, 168.0), Sense::hover());
                paint_playlist_hero_backdrop(ui.painter(), hr);
                let back_c = Pos2::new(hr.left() + 26.0, hr.top() + 26.0);
                let back_r = Rect::from_center_size(back_c, Vec2::splat(36.0));
                let back_resp = ui.interact(back_r, Id::new("hero_back"), Sense::click());
                ui.painter().circle_filled(back_c, 18.0, Color32::from_black_alpha(if back_resp.hovered() { 185 } else { 130 }));
                icons::paint(ui.painter(), Icon::ChevronLeft, back_c, 20.0, Color32::WHITE);
                if back_resp.on_hover_text("Back").clicked() {
                    close_collection = true;
                }
                if is_downloads_view {
                    let fld_r = Rect::from_min_size(Pos2::new(hr.right() - 122.0, hr.top() + 12.0), Vec2::new(110.0, 30.0));
                    let fld_resp = ui.interact(fld_r, Id::new("dl_open_folder_hero"), Sense::click());
                    ui.painter().rect_filled(fld_r, CornerRadius::same(15), Color32::from_black_alpha(if fld_resp.hovered() { 190 } else { 135 }));
                    ui.painter().text(fld_r.center(), egui::Align2::CENTER_CENTER, "Open Folder", egui::FontId::proportional(12.0), Color32::WHITE);
                    if fld_resp.clicked() {
                        open_folder_in_explorer(&self.player.store.downloads_dir);
                    }
                }
            } else {
                let (hr, _) = ui.allocate_exact_size(Vec2::new(hero_w, 224.0), Sense::hover());
                let top_tint = cover_art_pal
                    .map(|ap| blend(ap.dark, ap.rgb, 0.20))
                    .unwrap_or_else(|| blend(pal.surface, pal.highlight, 0.25));
                paint_vertical_gradient(ui.painter(), hr, top_tint, pal.primary);
                ui.painter().rect_stroke(hr, CornerRadius::same(18), Stroke::new(1.0_f32, with_alpha(pal.border, 90)), egui::StrokeKind::Inside);

                // Top-left Back circle button
                let back_c = Pos2::new(hr.left() + 26.0, hr.top() + 26.0);
                let back_r = Rect::from_center_size(back_c, Vec2::splat(36.0));
                let back_resp = ui.interact(back_r, Id::new("coll_hero_back"), Sense::click());
                ui.painter().circle_filled(back_c, 18.0, Color32::from_black_alpha(if back_resp.hovered() { 185 } else { 130 }));
                icons::paint(ui.painter(), Icon::ChevronLeft, back_c, 20.0, Color32::WHITE);
                if back_resp.on_hover_text("Back").clicked() {
                    close_collection = true;
                }

                // Top-right Rename / Delete / Options circle buttons (matching PlaylistDetailView.tsx:448-514)
                let mut rx = hr.right() - 26.0;
                if let Some(ref pid) = pid_opt {
                    let more_c = Pos2::new(rx, hr.top() + 26.0);
                    let more_r = Rect::from_center_size(more_c, Vec2::splat(34.0));
                    let more_resp = ui.interact(more_r, Id::new("coll_hero_more"), Sense::click());
                    ui.painter().circle_filled(more_c, 17.0, Color32::from_black_alpha(if more_resp.hovered() { 185 } else { 130 }));
                    icons::paint(ui.painter(), Icon::MoreVertical, more_c, 16.0, Color32::WHITE);
                    if more_resp.on_hover_text("Playlist Options").clicked() {
                        self.extra.playlist_menu_id = Some(pid.clone());
                    }
                    rx -= 42.0;

                    let del_c = Pos2::new(rx, hr.top() + 26.0);
                    let del_r = Rect::from_center_size(del_c, Vec2::splat(34.0));
                    let del_resp = ui.interact(del_r, Id::new("coll_hero_del"), Sense::click());
                    ui.painter().circle_filled(del_c, 17.0, Color32::from_black_alpha(if del_resp.hovered() { 185 } else { 130 }));
                    icons::paint(ui.painter(), Icon::Trash, del_c, 15.0, if del_resp.hovered() { Color32::from_rgb(251, 113, 133) } else { Color32::WHITE });
                    if del_resp.on_hover_text("Delete Playlist").clicked() {
                        self.player.delete_playlist(pid);
                        close_collection = true;
                    }
                    rx -= 42.0;

                    let ren_c = Pos2::new(rx, hr.top() + 26.0);
                    let ren_r = Rect::from_center_size(ren_c, Vec2::splat(34.0));
                    let ren_resp = ui.interact(ren_r, Id::new("coll_hero_ren"), Sense::click());
                    ui.painter().circle_filled(ren_c, 17.0, Color32::from_black_alpha(if ren_resp.hovered() { 185 } else { 130 }));
                    icons::paint(ui.painter(), Icon::Edit, ren_c, 15.0, Color32::WHITE);
                    if ren_resp.on_hover_text("Rename Playlist").clicked() {
                        self.renaming_playlist_id = Some(pid.clone());
                        self.rename_buf = title.clone();
                    }
                } else if (is_mix_view || matches!(kind, CollectionKind::Remote { .. })) && !raw_list.is_empty() {
                    let saved = self.saved_mix_names.contains(&title);
                    let sv_r = Rect::from_min_size(Pos2::new(hr.right() - 148.0, hr.top() + 12.0), Vec2::new(136.0, 30.0));
                    let sv_resp = ui.interact(sv_r, Id::new("mix_save_hero"), Sense::click());
                    ui.painter().rect_filled(
                        sv_r,
                        CornerRadius::same(15),
                        if saved {
                            pal.highlight
                        } else {
                            Color32::from_black_alpha(if sv_resp.hovered() { 195 } else { 140 })
                        },
                    );
                    ui.painter().text(
                        sv_r.center(),
                        egui::Align2::CENTER_CENTER,
                        if saved { "✓ Saved Playlist" } else { "+ Save Playlist" },
                        egui::FontId::proportional(12.0),
                        if saved { pal.text_inverse } else { Color32::WHITE },
                    );
                    if sv_resp.clicked() && !saved {
                        self.player.save_mix_as_playlist(&title, &subtitle, raw_list.clone());
                        self.saved_mix_names.insert(title.clone());
                        self.show_toast(format!("Saved '{title}' to your playlists"), now_s as f64);
                    }
                } else if matches!(kind, CollectionKind::Recent) && !raw_list.is_empty() {
                    let clr_r = Rect::from_min_size(Pos2::new(hr.right() - 122.0, hr.top() + 12.0), Vec2::new(110.0, 30.0));
                    let clr_resp = ui.interact(clr_r, Id::new("recent_clr_hero"), Sense::click());
                    ui.painter().rect_filled(clr_r, CornerRadius::same(15), Color32::from_black_alpha(if clr_resp.hovered() { 190 } else { 135 }));
                    ui.painter().text(clr_r.center(), egui::Align2::CENTER_CENTER, "Clear History", egui::FontId::proportional(12.0), Color32::WHITE);
                    if clr_resp.clicked() {
                        self.player.clear_recently_played();
                        self.show_toast("Cleared listening history.", now_s as f64);
                    }
                }

                // Centered 140×140 Artwork Thumbnail (matching PlaylistDetailView.tsx:517-526)
                let art_r = Rect::from_center_size(Pos2::new(hr.center().x, hr.center().y + 12.0), Vec2::splat(140.0));
                let art_resp = ui.interact(art_r, Id::new("coll_hero_cover"), if pid_opt.is_some() { Sense::click() } else { Sense::hover() });
                paint_rounded_cover(ui.painter(), art_r, 16.0, cover_tex.as_ref(), pal.card, pal.text_secondary);
                ui.painter().rect_stroke(art_r, CornerRadius::same(16), Stroke::new(1.0_f32, Color32::from_white_alpha(32)), egui::StrokeKind::Inside);
                if art_resp.hovered() && pid_opt.is_some() {
                    ui.painter().rect_filled(art_r, CornerRadius::same(16), Color32::from_black_alpha(125));
                    icons::paint(ui.painter(), Icon::ImagePlus, art_r.center(), 26.0, Color32::WHITE);
                }
                if art_resp.clicked() {
                    if let Some(ref pid) = pid_opt {
                        let old_c = custom_cover_opt.clone();
                        let p = self.player.clone();
                        let covers = self.covers.clone();
                        let pid_c = pid.clone();
                        let egui_ctx = ctx.clone();
                        std::thread::spawn(move || {
                            if let Some(img) = run_win_open_image_dialog("Choose Playlist Cover") {
                                if let Some(o) = old_c { covers.evict(&o); }
                                if let Some(n) = p.set_playlist_cover(&pid_c, Some(img.to_string_lossy().into_owned())) {
                                    covers.evict(&n);
                                }
                                egui_ctx.request_repaint();
                            }
                        });
                    }
                }
            }

            if close_collection {
                self.collection = None;
                self.coll_select_mode = false;
                self.coll_selected_ids.clear();
                self.coll_batch_pl_picker = false;
                return;
            }

            // 2. 5-BUTTON PLAYBACK ACTION BAR (Play All, Shuffle, Queue Playlist, Save to Library, Share — matching PlaylistDetailView.tsx:532-578)
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if accent_circle_btn(ui, "coll_play_all", Icon::Play, 46.0, pal)
                    .on_hover_text("Play All")
                    .clicked()
                    && !list.is_empty()
                {
                    self.player.play_queue(list.clone(), 0);
                }
                ui.add_space(14.0);
                if icon_btn(
                    ui,
                    "coll_shuf",
                    Icon::Shuffle,
                    38.0,
                    20.0,
                    if snap.is_shuffle && !snap.is_smart_shuffle { pal.highlight } else { pal.text_primary },
                    pal.card,
                )
                .on_hover_text(if snap.is_smart_shuffle {
                    "Switch to regular Shuffle"
                } else if snap.is_shuffle {
                    "Turn shuffle off"
                } else {
                    "Shuffle play"
                })
                .clicked()
                {
                    if (!snap.is_shuffle || snap.is_smart_shuffle) && !list.is_empty() {
                        self.player.play_shuffled(list.clone());
                    } else {
                        self.player.toggle_shuffle();
                    }
                }
                ui.add_space(10.0);
                if pill_btn(ui, "✦ Smart Shuffle", snap.is_smart_shuffle, pal)
                    .on_hover_text("Shuffle this playlist and automatically mix in suggested songs")
                    .clicked()
                    && !list.is_empty()
                {
                    self.player.play_smart_shuffle(list.clone());
                    self.show_toast(
                        if self.player.offline_only() {
                            "Smart Shuffle on (offline — shuffling playlist only)"
                        } else {
                            "Smart Shuffle on — adding suggested songs"
                        },
                        now_s as f64,
                    );
                }
                ui.add_space(14.0);
                if icon_btn(ui, "coll_queue_all", Icon::ListPlus, 38.0, 20.0, pal.text_primary, pal.card)
                    .on_hover_text("Add all to queue")
                    .clicked()
                    && !list.is_empty()
                {
                    let n = list.len();
                    self.player.append_tracks_to_queue(list.clone());
                    self.show_toast(format!("Added {n} songs to queue"), now_s as f64);
                }
                ui.add_space(14.0);
                let all_saved = !raw_list.is_empty()
                    && raw_list.iter().all(|t| snap.tracks.iter().any(|x| x.id == t.id));
                if icon_btn(
                    ui,
                    "coll_save_lib",
                    Icon::Check,
                    38.0,
                    20.0,
                    if all_saved { pal.highlight } else { pal.text_secondary },
                    pal.card,
                )
                .on_hover_text("Save all songs to Library")
                .clicked()
                    && !raw_list.is_empty()
                {
                    let added = self.player.add_tracks_to_library(raw_list.clone());
                    self.show_toast(
                        if added > 0 { format!("Saved {added} songs to Library") } else { "All songs already in Library".into() },
                        now_s as f64,
                    );
                }
                ui.add_space(14.0);
                if icon_btn(ui, "coll_share_btn", Icon::Share, 38.0, 20.0, pal.text_primary, pal.card)
                    .on_hover_text("Copy shareable playlist link")
                    .clicked()
                    && !raw_list.is_empty()
                {
                    ctx.copy_text(playlist_share_url(&title, &raw_list));
                    self.show_toast("Copied playlist share link!", now_s as f64);
                }
            });

            // 3. TITLE & UPPERCASE SUBTITLE (matching PlaylistDetailView.tsx:583-590)
            ui.add_space(12.0);
            if self.renaming_playlist_id.as_deref() == pid_opt.as_deref() && pid_opt.is_some() {
                ui.horizontal(|ui| {
                    let ren_e = ui.add(egui::TextEdit::singleline(&mut self.rename_buf).desired_width(260.0));
                    if (ren_e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        || pill_btn(ui, "Save", true, pal).clicked()
                    {
                        if let Some(ref pid) = pid_opt {
                            self.player.rename_playlist(pid, &self.rename_buf);
                        }
                        self.renaming_playlist_id = None;
                    }
                    if pill_btn(ui, "Cancel", false, pal).clicked() {
                        self.renaming_playlist_id = None;
                    }
                });
            } else {
                ui.label(RichText::new(&title).strong().size(30.0).color(pal.text_primary));
            }
            ui.label(RichText::new(subtitle.to_ascii_uppercase()).strong().size(12.0).color(pal.text_secondary));
            if self.extra.editing_desc_pid.as_deref() == pid_opt.as_deref() && pid_opt.is_some() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.extra.desc_buf).hint_text("Playlist description...").desired_width(280.0));
                    if pill_btn(ui, "Save", true, pal).clicked() {
                        if let Some(ref pid) = pid_opt {
                            self.player.set_playlist_description(pid, Some(self.extra.desc_buf.clone()));
                        }
                        self.extra.editing_desc_pid = None;
                    }
                });
            } else if let Some(ref desc) = pl_desc_opt {
                ui.add_space(2.0);
                ui.label(RichText::new(desc).size(12.5).color(pal.text_secondary));
            }

            // 4. UTILITY & SORT BAR (count · Sort cycle · total duration | Download · Search · CSV · Options)
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} songs", raw_list.len())).strong().size(12.5).color(pal.text_primary));
                let sort_lbl = format!("Sort: {}", self.coll_sort.label());
                if pill_btn(ui, &sort_lbl, self.coll_sort != CollSort::Default, pal)
                    .on_hover_text("Cycle track sort order (Default / Title A-Z / Artist A-Z / Shortest / Longest)")
                    .clicked()
                {
                    self.coll_sort = self.coll_sort.next();
                }
                if total_secs > 0 {
                    ui.label(RichText::new(format!("· {}", format_duration_words(total_secs))).size(12.5).color(pal.text_secondary));
                }
                if !raw_list.is_empty() {
                    let (ready_cnt, dl_bytes) = self.player.collection_offline_summary(&raw_list);
                    if ready_cnt > 0 {
                        let size_suffix = if dl_bytes > 0 {
                            format!(" ({})", format_file_size(dl_bytes))
                        } else {
                            String::new()
                        };
                        let (off_lbl, off_col) = if ready_cnt == raw_list.len() {
                            (format!("· All offline ✓{size_suffix}"), pal.highlight)
                        } else {
                            (
                                format!("· {ready_cnt}/{} offline{size_suffix}", raw_list.len()),
                                pal.text_secondary,
                            )
                        };
                        ui.label(RichText::new(off_lbl).size(12.0).color(off_col));
                    }
                }
                if !raw_list.is_empty()
                    && pill_btn(
                        ui,
                        if self.coll_select_mode { "Done" } else { "Select" },
                        self.coll_select_mode,
                        pal,
                    )
                    .on_hover_text("Select multiple songs for batch actions")
                    .clicked()
                {
                    self.coll_select_mode = !self.coll_select_mode;
                    if !self.coll_select_mode {
                        self.coll_selected_ids.clear();
                        self.coll_batch_pl_picker = false;
                    }
                }
                if is_downloads_view {
                    let smart_cnt = self.player.smart_download_count();
                    if smart_cnt > 0 {
                        let clr_lbl = format!("{} ({smart_cnt})", i18n::tr(lang, "Clear Smart Downloads"));
                        if pill_btn(ui, &clr_lbl, false, pal)
                            .on_hover_text("Remove auto-downloaded Smart Downloads (keeps manual downloads)")
                            .clicked()
                        {
                            let removed = self.player.clear_smart_downloads();
                            self.show_toast(
                                format!("Cleared {removed} smart-downloaded track(s)."),
                                now_s as f64,
                            );
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(ref pid) = pid_opt {
                        if icon_btn(ui, "coll_pl_more", Icon::MoreVertical, 30.0, 16.0, pal.text_secondary, pal.card)
                            .on_hover_text("Playlist options")
                            .clicked()
                        {
                            self.extra.playlist_menu_id = Some(pid.clone());
                        }
                        if !raw_list.is_empty()
                            && icon_btn(ui, "coll_csv", Icon::Save, 30.0, 15.0, pal.text_secondary, pal.card)
                                .on_hover_text("Export playlist to CSV")
                                .clicked()
                        {
                            let csv = self.player.export_playlist_csv(pid);
                            let fname = format!("{}.csv", title.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_"));
                            std::thread::spawn(move || {
                                if let Some(path) = run_win_save_csv_dialog(&fname) {
                                    let _ = std::fs::write(path, csv);
                                }
                            });
                            self.show_toast("Choose location to save CSV...", now_s as f64);
                        }
                    }
                    if icon_btn(
                        ui,
                        "coll_search_toggle",
                        Icon::Search,
                        30.0,
                        15.0,
                        if self.coll_search_open || !self.coll_filter.is_empty() { pal.highlight } else { pal.text_secondary },
                        pal.card,
                    )
                    .on_hover_text("Filter songs in this list")
                    .clicked()
                    {
                        self.coll_search_open = !self.coll_search_open;
                        if !self.coll_search_open {
                            self.coll_filter.clear();
                        }
                    }
                    if !raw_list.is_empty() && !is_downloads_view {
                        let dl_col = if already_downloaded { pal.highlight } else { pal.text_secondary };
                        let dl_tip = if already_downloaded { "All songs downloaded" } else { "Download playlist offline" };
                        if icon_btn(ui, "coll_dl_all", if already_downloaded { Icon::Check } else { Icon::Download }, 30.0, 16.0, dl_col, pal.card)
                            .on_hover_text(dl_tip)
                            .clicked()
                        {
                            if already_downloaded {
                                self.show_toast("You already downloaded this playlist", now_s as f64);
                            } else {
                                self.player.download_playlist(title.clone(), raw_list.clone());
                            }
                        }
                    }
                });
            });

            if self.coll_search_open || !self.coll_filter.is_empty() {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.coll_filter)
                            .hint_text("Search in this list...")
                            .desired_width((ui.available_width() - 36.0).clamp(180.0, 360.0)),
                    );
                    if !self.coll_filter.is_empty()
                        && icon_btn(ui, "coll_filter_clr", Icon::Close, 26.0, 13.0, pal.text_secondary, pal.card).clicked()
                    {
                        self.coll_filter.clear();
                    }
                });
            }

            if self.coll_select_mode && !list.is_empty() {
                ui.add_space(8.0);
                let sel_tracks: Vec<Track> = list
                    .iter()
                    .filter(|t| self.coll_selected_ids.contains(&t.id))
                    .cloned()
                    .collect();
                let n_sel = sel_tracks.len();
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, with_alpha(pal.highlight, 130)))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("{n_sel} selected"))
                                    .strong()
                                    .size(12.5)
                                    .color(pal.text_primary),
                            );
                            if pill_btn(ui, "Select All", false, pal).clicked() {
                                for t in &list {
                                    self.coll_selected_ids.insert(t.id.clone());
                                }
                            }
                            if n_sel > 0 && pill_btn(ui, "Clear", false, pal).clicked() {
                                self.coll_selected_ids.clear();
                                self.coll_batch_pl_picker = false;
                            }
                            if n_sel > 0 {
                                if pill_btn(ui, &format!("Queue ({n_sel})"), true, pal).clicked() {
                                    self.player.append_tracks_to_queue(sel_tracks.clone());
                                    self.show_toast(format!("Added {n_sel} song(s) to queue"), now_s as f64);
                                }
                                if !snap.playlists.is_empty()
                                    && pill_btn(ui, "+ Playlist", self.coll_batch_pl_picker, pal).clicked()
                                {
                                    self.coll_batch_pl_picker = !self.coll_batch_pl_picker;
                                }
                                if !is_downloads_view
                                    && pill_btn(ui, "Download", false, pal).clicked()
                                {
                                    self.player.download_playlist(format!("{n_sel} selected"), sel_tracks.clone());
                                    self.show_toast(format!("Queued {n_sel} song(s) for download"), now_s as f64);
                                }
                                let can_batch_rm = pid_opt.is_some()
                                    || is_downloads_view
                                    || matches!(kind, CollectionKind::Favorites);
                                if can_batch_rm && pill_btn(ui, "Remove", false, pal).clicked() {
                                    for t in &sel_tracks {
                                        if let Some(ref pid) = pid_opt {
                                            self.player.remove_track_from_playlist(pid, &t.id);
                                        } else if is_downloads_view {
                                            self.player.remove_download(&t.id);
                                        } else if matches!(kind, CollectionKind::Favorites) {
                                            self.player.toggle_favorite(t);
                                        }
                                    }
                                    self.coll_selected_ids.clear();
                                    self.show_toast(format!("Removed {n_sel} song(s)"), now_s as f64);
                                }
                            }
                        });
                        if self.coll_batch_pl_picker && n_sel > 0 {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Add to:").size(12.0).color(pal.text_secondary));
                                for pl in &snap.playlists {
                                    if pill_btn(ui, &pl.name, false, pal).clicked() {
                                        let added = self.player.add_tracks_to_playlist(&pl.id, &sel_tracks);
                                        self.show_toast(
                                            format!("Added {added} new song(s) to '{}'", pl.name),
                                            now_s as f64,
                                        );
                                        self.coll_batch_pl_picker = false;
                                    }
                                }
                            });
                        }
                    });
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(8.0);

            // ACTIVE DOWNLOADS (with per-item Cancel button matching DownloadsView.tsx:120-176)
            if !active_dls.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("ACTIVE DOWNLOADS").size(11.5).strong().color(pal.text_secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill_btn(ui, if dl_paused { "Resume" } else { "Pause" }, dl_paused, pal).clicked() {
                            self.player.set_downloads_paused(!dl_paused);
                        }
                    });
                });
                ui.add_space(6.0);
                for ad in &active_dls {
                    let frac = if ad.total > 0 { (ad.bytes as f32 / ad.total as f32).clamp(0.0, 1.0) } else { 0.08 };
                    let pct = (frac * 100.0).round() as u32;
                    egui::Frame::NONE
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_width((ui.available_width() - 120.0).max(140.0));
                                    ui.add(egui::Label::new(RichText::new(&ad.title).strong().size(13.5)).truncate());
                                    let mb_done = ad.bytes as f64 / (1024.0 * 1024.0);
                                    let sub_lbl = if ad.total > 0 {
                                        format!("{mb_done:.1} / {:.1} MB ({pct}%)", ad.total as f64 / (1024.0 * 1024.0))
                                    } else {
                                        ad.status.clone()
                                    };
                                    ui.label(RichText::new(sub_lbl).size(11.5).color(pal.text_secondary));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon_btn(ui, ("dl_cancel", &ad.track_id), Icon::Trash, 28.0, 14.0, pal.text_secondary, pal.surface)
                                        .on_hover_text("Cancel download")
                                        .clicked()
                                    {
                                        self.player.cancel_download(&ad.track_id);
                                    }
                                    ui.label(RichText::new(format!("{pct}%")).strong().size(12.0).color(pal.highlight));
                                });
                            });
                            ui.add_space(4.0);
                            ui.add(egui::ProgressBar::new(frac).fill(pal.highlight));
                        });
                    ui.add_space(6.0);
                }
                ui.add_space(8.0);
            }

            // DOWNLOAD QUEUE / FAILED ITEMS (with Retry failed, Pause/Resume, Clear — matching DownloadsView.tsx:179-249)
            if is_downloads_view && (!failed_dls.is_empty() || dl_paused) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("DOWNLOAD QUEUE · {}", failed_dls.len())).size(11.5).strong().color(pal.text_secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !failed_dls.is_empty() && pill_btn(ui, "Clear", false, pal).clicked() {
                            self.player.clear_failed_downloads();
                        }
                        if pill_btn(ui, if dl_paused { "Resume" } else { "Pause" }, dl_paused, pal).clicked() {
                            self.player.set_downloads_paused(!dl_paused);
                        }
                        if !failed_dls.is_empty() && pill_btn(ui, "Retry failed", true, pal).clicked() {
                            self.player.retry_all_failed_downloads();
                        }
                    });
                });
                if dl_paused {
                    ui.add_space(4.0);
                    ui.label(RichText::new("Downloads are paused. Click Resume to continue.").size(12.0).color(pal.highlight));
                }
                ui.add_space(6.0);
                for (fi, (ft, err)) in failed_dls.iter().enumerate() {
                    let ftex = ft.cover_url.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(h, _)| h);
                    egui::Frame::NONE
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(244, 63, 94, 90)))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (ar, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                                paint_rounded_cover(ui.painter(), ar, 8.0, ftex.as_ref(), pal.surface, pal.text_secondary);
                                ui.vertical(|ui| {
                                    ui.set_width((ui.available_width() - 120.0).max(120.0));
                                    ui.add(egui::Label::new(RichText::new(&ft.title).strong().size(13.5)).truncate());
                                    ui.add(egui::Label::new(RichText::new(format!("Failed — {err}")).size(11.5).color(Color32::from_rgb(251, 113, 133))).truncate());
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon_btn(ui, ("dl_rm_fail", fi, &ft.id), Icon::Trash, 28.0, 14.0, pal.text_secondary, pal.surface)
                                        .on_hover_text("Remove")
                                        .clicked()
                                    {
                                        self.player.remove_failed_download(&ft.id);
                                    }
                                    if pill_btn(ui, "Retry", false, pal).clicked() {
                                        self.player.remove_failed_download(&ft.id);
                                        self.player.download_track(ft.clone());
                                    }
                                });
                            });
                        });
                    ui.add_space(6.0);
                }
                ui.add_space(8.0);
            }

            if is_remote_loading && list.is_empty() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading tracks...");
                });
            } else if list.is_empty() && active_dls.is_empty() && failed_dls.is_empty() {
                ui.add_space(18.0);
                ui.label(RichText::new("No songs here yet.").color(pal.text_secondary));
            }
            let total_len = list.len();
            let allow_pl_drag = can_reorder
                && !self.coll_select_mode
                && self.coll_sort == CollSort::Default
                && self.coll_filter.is_empty()
                && total_len == raw_list.len()
                && total_len > 1;
            let pl_esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if !allow_pl_drag
                || pl_esc
                || self.playlist_drag.as_ref().is_some_and(|(p, idx)| {
                    pid_opt.as_deref() != Some(p.as_str()) || *idx >= total_len
                })
            {
                self.playlist_drag = None;
            }
            let pl_pointer = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
            let pl_primary_down = ctx.input(|i| i.pointer.primary_down());
            let mut pl_drop_slot: Option<(usize, f32, f32, f32)> = None;
            let mut pl_first_row: Option<(usize, Rect)> = None;
            let mut pl_last_row: Option<(usize, Rect)> = None;
            let pl_row_h = if snap.settings.compact_view || snap.settings.icon_size == "compact" {
                46.0
            } else if snap.settings.icon_size == "large" {
                66.0
            } else {
                56.0
            };

            for (idx, t) in list.iter().enumerate() {
                if self.coll_select_mode {
                    ui.horizontal(|ui| {
                        let mut checked = self.coll_selected_ids.contains(&t.id);
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                self.coll_selected_ids.insert(t.id.clone());
                            } else {
                                self.coll_selected_ids.remove(&t.id);
                            }
                        }
                        ui.vertical(|ui| {
                            self.draw_track_row(ui, ctx, snap, pal, now_s, &title, t, &list, idx, pid_opt.as_deref());
                        });
                    });
                } else if can_reorder && self.coll_sort == CollSort::Default && self.coll_filter.is_empty() && total_len == raw_list.len() {
                    let pid = pid_opt.as_ref().unwrap().clone();
                    let is_dragged_src = self
                        .playlist_drag
                        .as_ref()
                        .is_some_and(|(p, from)| p == &pid && *from == idx);
                    let mut started_row_drag = false;
                    let row_resp = ui
                        .horizontal(|ui| {
                            if allow_pl_drag {
                                let (grip_r, grip_resp) = ui.allocate_exact_size(
                                    Vec2::new(20.0, pl_row_h),
                                    Sense::click_and_drag(),
                                );
                                let grip_col = if is_dragged_src {
                                    pal.highlight
                                } else if grip_resp.hovered() {
                                    pal.text_primary
                                } else {
                                    with_alpha(pal.text_secondary, 115)
                                };
                                paint_drag_grip(ui.painter(), grip_r.center(), grip_col);
                                if grip_resp.hovered() && self.playlist_drag.is_none() {
                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                }
                                if grip_resp.on_hover_text("Drag to reorder").drag_started() {
                                    started_row_drag = true;
                                }
                            }
                            if idx > 0 && icon_btn(ui, ("mv_up", idx), Icon::ArrowUp, 24.0, 12.0, pal.text_secondary, pal.card).clicked() {
                                self.player.move_playlist_track(&pid, idx, idx - 1);
                            }
                            if idx + 1 < total_len && icon_btn(ui, ("mv_dn", idx), Icon::ArrowDown, 24.0, 12.0, pal.text_secondary, pal.card).clicked() {
                                self.player.move_playlist_track(&pid, idx, idx + 1);
                            }
                            ui.vertical(|ui| {
                                if self.draw_track_row(ui, ctx, snap, pal, now_s, &title, t, &list, idx, pid_opt.as_deref()) {
                                    started_row_drag = true;
                                }
                            });
                        })
                        .response;

                    let row_r = row_resp.rect;
                    if allow_pl_drag && started_row_drag && self.playlist_drag.is_none() {
                        self.playlist_drag = Some((pid.clone(), idx));
                    }
                    if is_dragged_src {
                        ui.painter().rect_filled(row_r, CornerRadius::same(10), with_alpha(pal.highlight, 26));
                        ui.painter().rect_stroke(
                            row_r,
                            CornerRadius::same(10),
                            Stroke::new(1.0_f32, with_alpha(pal.highlight, 150)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if self.playlist_drag.is_some() {
                        if pl_first_row.is_none() {
                            pl_first_row = Some((idx, row_r));
                        }
                        pl_last_row = Some((idx, row_r));
                        if let Some(pp) = pl_pointer {
                            if pp.y >= row_r.top() - 4.0
                                && pp.y <= row_r.bottom() + 4.0
                                && pp.x >= row_r.left() - 28.0
                                && pp.x <= row_r.right() + 28.0
                            {
                                let after = pp.y > row_r.center().y;
                                let raw_slot = if after { idx + 1 } else { idx };
                                let line_y = if after { row_r.bottom() + 1.0 } else { row_r.top() - 1.0 };
                                pl_drop_slot = Some((raw_slot, line_y, row_r.left(), row_r.right()));
                            }
                        }
                    }
                } else {
                    self.draw_track_row(ui, ctx, snap, pal, now_s, &title, t, &list, idx, pid_opt.as_deref());
                }
            }

            if let Some((drag_pid, from_idx)) = self.playlist_drag.clone() {
                if pl_drop_slot.is_none() {
                    if let Some(pp) = pl_pointer {
                        if let Some((fi, fr)) = pl_first_row {
                            if pp.y < fr.top() && pp.y >= fr.top() - 36.0 && pp.x >= fr.left() - 28.0 && pp.x <= fr.right() + 28.0 {
                                pl_drop_slot = Some((fi, fr.top() - 1.0, fr.left(), fr.right()));
                            }
                        }
                        if pl_drop_slot.is_none() {
                            if let Some((li, lr)) = pl_last_row {
                                if pp.y > lr.bottom() && pp.y <= lr.bottom() + 36.0 && pp.x >= lr.left() - 28.0 && pp.x <= lr.right() + 28.0 {
                                    pl_drop_slot = Some((li + 1, lr.bottom() + 1.0, lr.left(), lr.right()));
                                }
                            }
                        }
                    }
                }
                if let Some((raw_slot, line_y, l, r)) = pl_drop_slot {
                    if compute_reorder_target(from_idx, raw_slot, total_len).is_some() {
                        paint_dnd_insertion_line(ui.painter(), l, r, line_y, pal.highlight);
                    }
                }
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                if let (Some(pp), Some(trk)) = (pl_pointer, list.get(from_idx)) {
                    paint_dnd_floating_badge(ctx, pp, &trk.title, &trk.artist, pal);
                }
                if !pl_primary_down {
                    if let Some((raw_slot, _, _, _)) = pl_drop_slot {
                        if let Some(to_idx) = compute_reorder_target(from_idx, raw_slot, total_len) {
                            self.player.reorder_playlist_track(&drag_pid, from_idx, to_idx);
                        }
                    }
                    self.playlist_drag = None;
                }
            }

            if let Some(ref pid) = pid_opt {
                if !offline_only {
                    ui.add_space(16.0);
                    egui::Frame::NONE
                        .fill(pal.surface)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(16.0)
                        .show(ui, |ui| {
                            ui.label(RichText::new("Add songs to this playlist").size(16.5).strong().color(pal.text_primary));
                            ui.label(
                                RichText::new("Search YouTube Music, select multiple tracks, and add them in one click.")
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                let input_w = (ui.available_width() - 122.0).max(200.0);
                                let q_resp = egui::Frame::NONE
                                    .fill(pal.card)
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .corner_radius(CornerRadius::same(99))
                                    .inner_margin(egui::Margin::symmetric(12, 6))
                                    .show(ui, |ui| {
                                        ui.set_width(input_w);
                                        ui.horizontal(|ui| {
                                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                            icons::paint(ui.painter(), Icon::Search, ir.center(), 14.0, pal.text_secondary);
                                            let edit_w = (ui.available_width() - if self.pl_add_query.is_empty() { 4.0 } else { 26.0 }).max(100.0);
                                            let er = ui.add(
                                                egui::TextEdit::singleline(&mut self.pl_add_query)
                                                    .hint_text("Search songs or artists to add...")
                                                    .frame(egui::Frame::NONE)
                                                    .desired_width(edit_w),
                                            );
                                            if !self.pl_add_query.is_empty()
                                                && icon_btn(ui, "pl_add_clr_q", Icon::Close, 20.0, 11.0, pal.text_secondary, pal.surface).clicked()
                                            {
                                                self.pl_add_query.clear();
                                                self.pl_add_selected_ids.clear();
                                                self.pl_add_results.lock().unwrap().clear();
                                                *self.pl_add_searched_empty.lock().unwrap() = false;
                                            }
                                            er
                                        })
                                        .inner
                                    })
                                    .inner;
                                ui.add_space(6.0);
                                let run_q = ((q_resp.lost_focus() || q_resp.has_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                    || pill_btn(ui, "Search", !self.pl_add_query.trim().is_empty(), pal).clicked();
                                if run_q && !self.pl_add_query.trim().is_empty() {
                                    let q = self.pl_add_query.trim().to_string();
                                    let my_gen = self.pl_add_gen.fetch_add(1, Ordering::Relaxed) + 1;
                                    let p = self.player.clone();
                                    let res_arc = self.pl_add_results.clone();
                                    let busy_arc = self.pl_add_searching.clone();
                                    let empty_arc = self.pl_add_searched_empty.clone();
                                    let gen_ref = self.pl_add_gen.clone();
                                    let egui_ctx = ctx.clone();
                                    self.pl_add_selected_ids.clear();
                                    *busy_arc.lock().unwrap() = true;
                                    *empty_arc.lock().unwrap() = false;
                                    self.player.runtime.spawn(async move {
                                        let hits = p.youtube.search_songs(&q).await;
                                        if gen_ref.load(Ordering::Relaxed) == my_gen {
                                            let out: Vec<Track> = hits.into_iter().take(15).collect();
                                            *empty_arc.lock().unwrap() = out.is_empty();
                                            *res_arc.lock().unwrap() = out;
                                            *busy_arc.lock().unwrap() = false;
                                        }
                                        egui_ctx.request_repaint();
                                    });
                                }
                                if *self.pl_add_searching.lock().unwrap() {
                                    ui.spinner();
                                }
                            });

                            let add_hits = self.pl_add_results.lock().unwrap().clone();
                            let existing_ids: HashSet<&str> = raw_list.iter().map(|x| x.id.as_str()).collect();
                            self.pl_add_selected_ids.retain(|id| !existing_ids.contains(id.as_str()));

                            if add_hits.is_empty() && !*self.pl_add_searching.lock().unwrap() && *self.pl_add_searched_empty.lock().unwrap() {
                                ui.add_space(10.0);
                                ui.label(RichText::new("No matching songs found. Try a different search.").size(12.5).color(pal.text_secondary));
                            }

                            if !add_hits.is_empty() {
                                let selectable_ids: Vec<String> = add_hits
                                    .iter()
                                    .filter(|t| !existing_ids.contains(t.id.as_str()))
                                    .map(|t| t.id.clone())
                                    .collect();
                                let selected_tracks: Vec<Track> = add_hits
                                    .iter()
                                    .filter(|t| self.pl_add_selected_ids.contains(&t.id))
                                    .cloned()
                                    .collect();
                                let n_sel = selected_tracks.len();
                                let mut commit_batch = false;

                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("{} results", add_hits.len()))
                                            .size(12.0)
                                            .strong()
                                            .color(pal.text_secondary),
                                    );
                                    if !selectable_ids.is_empty() && pill_btn(ui, "Select all", false, pal).clicked() {
                                        for id in &selectable_ids {
                                            self.pl_add_selected_ids.insert(id.clone());
                                        }
                                    }
                                    if n_sel > 0 && pill_btn(ui, "Clear", false, pal).clicked() {
                                        self.pl_add_selected_ids.clear();
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if n_sel > 0
                                            && pill_btn(ui, &format!("+ Add {n_sel} selected"), true, pal).clicked()
                                        {
                                            commit_batch = true;
                                        }
                                    });
                                });
                                ui.add_space(8.0);

                                egui::ScrollArea::vertical()
                                    .id_salt("pl_add_results_scroll")
                                    .max_height(380.0)
                                    .show(ui, |ui| {
                                        for (hi, ht) in add_hits.iter().enumerate() {
                                            let already = existing_ids.contains(ht.id.as_str());
                                            let selected = !already && self.pl_add_selected_ids.contains(&ht.id);
                                            ui.push_id(("pl_add_row", hi, &ht.id), |ui| {
                                                let rw = ui.available_width().max(260.0);
                                                let (rr, _) = ui.allocate_exact_size(Vec2::new(rw, 58.0), Sense::hover());
                                                let row_hovered = ui.rect_contains_pointer(rr);
                                                let bg = if selected {
                                                    with_alpha(pal.highlight, 28)
                                                } else if row_hovered && !already {
                                                    with_alpha(pal.card, 230)
                                                } else {
                                                    with_alpha(pal.card, 145)
                                                };
                                                let bdr = if selected {
                                                    with_alpha(pal.highlight, 185)
                                                } else if row_hovered {
                                                    pal.border
                                                } else {
                                                    with_alpha(pal.border, 100)
                                                };
                                                ui.painter().rect_filled(rr, CornerRadius::same(12), bg);
                                                ui.painter().rect_stroke(rr, CornerRadius::same(12), Stroke::new(1.0_f32, bdr), egui::StrokeKind::Inside);

                                                // Left checkbox (click anywhere on main row area toggles selection)
                                                let cb_r = Rect::from_center_size(Pos2::new(rr.left() + 22.0, rr.center().y), Vec2::splat(20.0));
                                                if already {
                                                    ui.painter().rect_filled(cb_r, CornerRadius::same(6), with_alpha(pal.highlight, 45));
                                                    icons::paint(ui.painter(), Icon::Check, cb_r.center(), 12.0, pal.highlight);
                                                } else if selected {
                                                    ui.painter().rect_filled(cb_r, CornerRadius::same(6), pal.highlight);
                                                    icons::paint(ui.painter(), Icon::Check, cb_r.center(), 12.0, pal.text_inverse);
                                                } else {
                                                    ui.painter().rect_stroke(
                                                        cb_r,
                                                        CornerRadius::same(6),
                                                        Stroke::new(1.5_f32, if row_hovered { pal.highlight } else { pal.text_secondary }),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                }

                                                // Cover art
                                                let art_r = Rect::from_center_size(Pos2::new(cb_r.right() + 31.0, rr.center().y), Vec2::splat(42.0));
                                                let tex = ht.cover_url.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(h, _)| h);
                                                paint_rounded_cover(ui.painter(), art_r, 8.0, tex.as_ref(), pal.surface, pal.text_secondary);

                                                // Right action controls: duration, preview play, single + Add / ✓ Added
                                                let btn_r = Rect::from_center_size(Pos2::new(rr.right() - 48.0, rr.center().y), Vec2::new(72.0, 28.0));
                                                let play_r = Rect::from_center_size(Pos2::new(btn_r.left() - 22.0, rr.center().y), Vec2::splat(28.0));
                                                let dur_x = play_r.left() - 10.0;
                                                let has_dur = ht.duration > 0.0;
                                                let text_left = art_r.right() + 12.0;
                                                let text_right = if has_dur { dur_x - 44.0 } else { play_r.left() - 8.0 };
                                                let text_w = (text_right - text_left).max(80.0);

                                                let sub_str = if !ht.album.trim().is_empty() && ht.album != ht.title {
                                                    format!("{} · {}", ht.artist, ht.album)
                                                } else {
                                                    ht.artist.clone()
                                                };
                                                let tg = elided_galley(ui.painter(), ht.title.clone(), 13.5, pal.text_primary, text_w, 1);
                                                let sg = elided_galley(ui.painter(), sub_str, 12.0, pal.text_secondary, text_w, 1);
                                                ui.painter().galley(Pos2::new(text_left, rr.center().y - tg.size().y * 0.95), tg, pal.text_primary);
                                                ui.painter().galley(Pos2::new(text_left, rr.center().y + 2.0), sg, pal.text_secondary);

                                                if has_dur {
                                                    ui.painter().text(
                                                        Pos2::new(dur_x, rr.center().y),
                                                        egui::Align2::RIGHT_CENTER,
                                                        format_time(ht.duration),
                                                        egui::FontId::proportional(11.5),
                                                        pal.text_secondary,
                                                    );
                                                }

                                                let row_click_r = Rect::from_min_max(rr.left_top(), Pos2::new(play_r.left() - 4.0, rr.bottom()));
                                                let row_resp = ui.interact(
                                                    row_click_r,
                                                    Id::new(("pl_add_sel", hi, &ht.id)),
                                                    if already { Sense::hover() } else { Sense::click() },
                                                );

                                                let play_resp = ui
                                                    .interact(play_r, Id::new(("pl_add_play", hi, &ht.id)), Sense::click())
                                                    .on_hover_text("Preview song");
                                                if row_hovered || play_resp.hovered() {
                                                    let pbg = if play_resp.hovered() { with_alpha(pal.highlight, 45) } else { with_alpha(pal.surface, 200) };
                                                    ui.painter().circle_filled(play_r.center(), 13.0, pbg);
                                                    icons::paint(ui.painter(), Icon::Play, play_r.center() + Vec2::new(1.0, 0.0), 12.0, pal.text_primary);
                                                }
                                                if play_resp.clicked() {
                                                    self.player.play_queue(add_hits.clone(), hi);
                                                }

                                                if already {
                                                    ui.painter().rect_filled(btn_r, CornerRadius::same(99), with_alpha(pal.highlight, 32));
                                                    ui.painter().rect_stroke(btn_r, CornerRadius::same(99), Stroke::new(1.0_f32, with_alpha(pal.highlight, 130)), egui::StrokeKind::Inside);
                                                    ui.painter().text(btn_r.center(), egui::Align2::CENTER_CENTER, "✓ Added", egui::FontId::proportional(11.5), pal.highlight);
                                                } else {
                                                    let add_resp = ui.interact(btn_r, Id::new(("pl_add_one", hi, &ht.id)), Sense::click());
                                                    let abg = if add_resp.hovered() { pal.highlight } else { pal.surface };
                                                    let acol = if add_resp.hovered() { pal.text_inverse } else { pal.text_primary };
                                                    ui.painter().rect_filled(btn_r, CornerRadius::same(99), abg);
                                                    ui.painter().rect_stroke(btn_r, CornerRadius::same(99), Stroke::new(1.0_f32, if add_resp.hovered() { pal.highlight } else { pal.border }), egui::StrokeKind::Inside);
                                                    ui.painter().text(btn_r.center(), egui::Align2::CENTER_CENTER, "+ Add", egui::FontId::proportional(11.5), acol);
                                                    if add_resp.clicked() {
                                                        self.player.add_track_to_playlist(pid, ht);
                                                        self.pl_add_selected_ids.remove(&ht.id);
                                                        self.show_toast(format!("Added '{}' to playlist", ht.title), now_s as f64);
                                                    } else if row_resp.clicked() {
                                                        if !self.pl_add_selected_ids.insert(ht.id.clone()) {
                                                            self.pl_add_selected_ids.remove(&ht.id);
                                                        }
                                                    }
                                                }
                                            });
                                            ui.add_space(6.0);
                                        }
                                    });

                                if n_sel > 0 {
                                    ui.add_space(8.0);
                                    egui::Frame::NONE
                                        .fill(pal.card)
                                        .stroke(Stroke::new(1.0_f32, with_alpha(pal.highlight, 150)))
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(egui::Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!("{n_sel} song(s) selected"))
                                                        .strong()
                                                        .size(12.5)
                                                        .color(pal.text_primary),
                                                );
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    if pill_btn(ui, &format!("Add {n_sel} songs"), true, pal).clicked() {
                                                        commit_batch = true;
                                                    }
                                                    if pill_btn(ui, "Clear", false, pal).clicked() {
                                                        self.pl_add_selected_ids.clear();
                                                    }
                                                });
                                            });
                                        });
                                }

                                if commit_batch && !selected_tracks.is_empty() {
                                    let added = self.player.add_tracks_to_playlist(pid, &selected_tracks);
                                    self.pl_add_selected_ids.clear();
                                    self.show_toast(
                                        format!("Added {added} song(s) to playlist"),
                                        now_s as f64,
                                    );
                                }
                            }
                        });
                }

                if !offline_only && !raw_list.is_empty() {
                    ui.add_space(18.0);
                    ui.separator();
                    ui.add_space(10.0);
                    let sug_list = self.extra.pl_suggestions.lock().unwrap().get(pid).cloned();
                    let loading_sug = *self.extra.pl_suggestions_loading.lock().unwrap();
                    if sug_list.is_none()
                        && !loading_sug
                        && !self.extra.pl_suggestions_auto_requested.contains(pid)
                    {
                        self.extra.pl_suggestions_auto_requested.insert(pid.clone());
                        self.fetch_playlist_suggestions(pid, &raw_list, ctx);
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("SUGGESTED SONGS").size(12.0).strong().color(pal.text_secondary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let btn_lbl = if sug_list.is_some() { "Refresh" } else { "Load Suggestions" };
                            if !loading_sug && pill_btn(ui, btn_lbl, false, pal).clicked() {
                                self.fetch_playlist_suggestions(pid, &raw_list, ctx);
                            }
                            if let Some(ref sugs) = sug_list {
                                if !sugs.is_empty() {
                                    ui.add_space(6.0);
                                    if pill_btn(ui, "+ Add all", false, pal).clicked() {
                                        let mut added = 0usize;
                                        for st in sugs {
                                            if !raw_list.iter().any(|x| x.id == st.id) {
                                                self.player.add_track_to_playlist(pid, st);
                                                added += 1;
                                            }
                                        }
                                        self.show_toast(
                                            if added > 0 { format!("Added {added} suggested songs") } else { "All suggested songs already added".into() },
                                            now_s as f64,
                                        );
                                    }
                                }
                            }
                        });
                    });
                    if loading_sug {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Finding related tracks...").size(12.5).color(pal.text_secondary));
                        });
                    } else if let Some(sugs) = sug_list {
                        ui.add_space(6.0);
                        for (si, st) in sugs.iter().enumerate() {
                            let in_pl = raw_list.iter().any(|x| x.id == st.id);
                            ui.horizontal(|ui| {
                                let btn_txt = if in_pl { "✓ Added" } else { "+ Add" };
                                if pill_btn(ui, btn_txt, in_pl, pal).clicked() && !in_pl {
                                    self.player.add_track_to_playlist(pid, st);
                                    self.show_toast(format!("Added '{}' to playlist", st.title), now_s as f64);
                                }
                                ui.vertical(|ui| {
                                    self.draw_track_row(ui, ctx, snap, pal, now_s, "pl_sug", st, &sugs, si, None);
                                });
                            });
                        }
                    }
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_track_row(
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
        let compact = snap.settings.compact_view || snap.settings.icon_size == "compact";
        let large = snap.settings.icon_size == "large";
        let row_h = if compact { 46.0 } else if large { 66.0 } else { 56.0 };
        let art_sz = if compact { 36.0 } else if large { 52.0 } else { 44.0 };

        let is_cur = snap.current_track.as_ref().map(|c| c.id == track.id).unwrap_or(false);
        let is_fav = snap.favorites.iter().any(|id| id == &track.id);
        let is_dl = snap.downloads.iter().any(|id| id == &track.id);
        let mut drag_started = false;

        ui.push_id((scope, idx, &track.id), |ui| {
            let row_w = ui.available_width().max(240.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
            if !ui.is_rect_visible(rect.expand(220.0)) {
                return;
            }
            let tex = track.cover_url.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(t, _)| t);
            let hovered = ui.rect_contains_pointer(rect);
            if is_cur {
                ui.painter().rect_filled(rect, CornerRadius::same(10), with_alpha(pal.highlight, 22));
            } else if hovered {
                ui.painter().rect_filled(rect, CornerRadius::same(10), with_alpha(pal.card, 200));
            }

            let is_smart_dl_badge = scope == "Downloads" && self.player.is_smart_download(&track.id);
            let is_local_badge = !is_smart_dl_badge && track.is_local.unwrap_or(false);
            let has_rm_btn = playlist_id.is_some() && hovered;
            let actions_w = (if has_rm_btn { 178.0 } else { 148.0 })
                + if is_smart_dl_badge { 58.0 } else if is_local_badge { 52.0 } else { 0.0 };
            let click_rect = Rect::from_min_max(rect.left_top(), Pos2::new(rect.right() - actions_w, rect.bottom()));
            let row_sense = if playlist_id.is_some() && !self.coll_select_mode {
                Sense::click_and_drag()
            } else {
                Sense::click()
            };
            let click_resp = ui.interact(click_rect, Id::new((scope, "row_click", idx, &track.id)), row_sense);
            if playlist_id.is_some()
                && !self.coll_select_mode
                && click_resp.dragged()
                && ctx.input(|i| {
                    i.pointer
                        .press_origin()
                        .zip(i.pointer.interact_pos())
                        .is_some_and(|(o, p)| (p - o).length() >= 6.0)
                })
            {
                drag_started = true;
            }

            let art_pad_y = (row_h - art_sz) * 0.5;
            let art_rect = Rect::from_min_size(rect.left_top() + Vec2::new(8.0, art_pad_y), Vec2::splat(art_sz));
            paint_rounded_cover(ui.painter(), art_rect, 8.0, tex.as_ref(), pal.card, pal.text_secondary);
            if is_cur && snap.is_playing {
                ui.painter().rect_filled(art_rect, CornerRadius::same(8), Color32::from_black_alpha(140));
                paint_eq_bars(ui.painter(), art_rect.center(), pal.on_dark(), now_s);
            } else if hovered {
                ui.painter().rect_filled(art_rect, CornerRadius::same(8), Color32::from_black_alpha(110));
                icons::paint(ui.painter(), Icon::Play, art_rect.center(), 16.0, Color32::WHITE);
            }

            let text_left = art_rect.right() + 12.0;
            let text_w = (click_rect.right() - text_left - 8.0).max(60.0);
            let title_col = if is_cur { pal.highlight } else { pal.text_primary };
            let t_galley = elided_galley(ui.painter(), track.title.clone(), 14.5, title_col, text_w, 1);
            let sub_txt = format!("{} · {}", track.artist, format_time(track.duration));
            let a_galley = elided_galley(ui.painter(), sub_txt, 12.0, pal.text_secondary, text_w, 1);
            let t_clip = Rect::from_min_size(Pos2::new(text_left, rect.top() + (row_h * 0.5 - 18.0).max(4.0)), Vec2::new(text_w, 20.0));
            let a_clip = Rect::from_min_size(Pos2::new(text_left, rect.top() + row_h * 0.5 + 2.0), Vec2::new(text_w, 18.0));
            ui.painter().with_clip_rect(t_clip).galley(t_clip.left_top(), t_galley, title_col);
            ui.painter().with_clip_rect(a_clip).galley(a_clip.left_top(), a_galley, pal.text_secondary);

            let cy = rect.center().y;
            let mut rx = rect.right() - 18.0;
            if paint_action_icon_at(ui, ("more", scope, idx), Pos2::new(rx, cy), Icon::MoreVertical, pal.text_secondary, pal.card, "More options").clicked() {
                self.options_track = Some((track.clone(), playlist_id.map(str::to_string)));
            }
            rx -= 30.0;
            if let Some(pid) = playlist_id {
                if hovered {
                    if paint_action_icon_at(
                        ui,
                        ("rm_pl", scope, idx),
                        Pos2::new(rx, cy),
                        Icon::Trash,
                        Color32::from_rgb(248, 113, 113),
                        pal.card,
                        "Remove from playlist",
                    )
                    .clicked()
                    {
                        self.player.remove_track_from_playlist(pid, &track.id);
                    }
                    rx -= 30.0;
                }
            }
            if paint_action_icon_at(ui, ("add_pl", scope, idx), Pos2::new(rx, cy), Icon::ListPlus, pal.text_secondary, pal.card, "Add to playlist").clicked() {
                self.playlist_picker_track = Some(track.clone());
            }
            rx -= 30.0;
            let dl_ico = if is_dl { Icon::Check } else { Icon::Download };
            let dl_col = if is_dl { pal.highlight } else { pal.text_secondary };
            let dl_tip = if is_dl {
                if hovered {
                    if let Some(sz) = self.player.track_offline_size_bytes(track) {
                        format!("Downloaded offline ({}) — click to remove", format_file_size(sz))
                    } else {
                        "Downloaded offline — click to remove".to_string()
                    }
                } else {
                    "Remove download".to_string()
                }
            } else {
                "Download offline".to_string()
            };
            if paint_action_icon_at(ui, ("dl", scope, idx), Pos2::new(rx, cy), dl_ico, dl_col, pal.card, &dl_tip).clicked() {
                if is_dl {
                    self.player.remove_download(&track.id);
                } else {
                    self.player.download_track(track.clone());
                }
            }
            rx -= 30.0;
            if paint_action_icon_at(ui, ("fav", scope, idx), Pos2::new(rx, cy), Icon::Heart { filled: is_fav }, if is_fav { pal.highlight } else { pal.text_secondary }, pal.card, "Like").clicked() {
                self.player.toggle_favorite(track);
            }
            if is_smart_dl_badge {
                let lang = snap.settings.language.as_str();
                paint_small_pill(
                    ui.painter(),
                    Pos2::new(rx - 20.0, cy),
                    i18n::tr(lang, "Smart"),
                    with_alpha(pal.highlight, 34),
                    with_alpha(pal.highlight, 150),
                    pal.highlight,
                );
            } else if is_local_badge {
                paint_small_pill(
                    ui.painter(),
                    Pos2::new(rx - 20.0, cy),
                    "Local",
                    with_alpha(pal.card, 210),
                    with_alpha(pal.border, 200),
                    pal.text_secondary,
                );
            }

            if hovered {
                self.note_hovered_track(ctx, snap, track, now_s as f64);
            }
            if click_resp.clicked() {
                if scope.starts_with("sr_") {
                    self.record_recent_track(track);
                }
                if (scope == "sr_song" || scope == "sr_vid") && track.is_you_tube.unwrap_or(false) {
                    // Matches SearchView.tsx:540 — plays immediately & fills Up Next with artist's Popular Songs
                    self.player.play_with_artist_top(track.clone(), list.to_vec());
                } else {
                    self.player.play_queue(list.to_vec(), idx);
                }
            }
            if click_resp.secondary_clicked() {
                self.open_context_menu(
                    ctx,
                    click_resp.rect.center(),
                    ContextMenuTarget::Track {
                        track: track.clone(),
                        list: list.to_vec(),
                        idx,
                        playlist_id: playlist_id.map(str::to_string),
                    },
                );
            }
        });
        drag_started
    }

    /// Your own page: photo, name and "About me", liked songs, who you follow and your playlists.
    fn draw_profile(&mut self, ui: &mut Ui, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette, now_s: f32) {
        let liked: Vec<Track> = snap.favorites.iter().filter_map(|id| snap.track_store.get(id).cloned()).collect();
        let bio = snap.settings.extra.get("profileBio").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let edit_id = Id::new("profile_editing");
        let mut editing = ctx.data(|d| d.get_temp::<bool>(edit_id)).unwrap_or(false);
        // A picture for a followed name: the saved photo, else a cover from one of their songs.
        let cover_of = |name: &str| {
            snap.track_store
                .values()
                .find(|t| t.artist.eq_ignore_ascii_case(name))
                .and_then(|t| t.cover_url.clone())
        };
        let section = |ui: &mut Ui, title: &str| {
            ui.add_space(24.0);
            ui.label(RichText::new(title).strong().size(20.0).color(pal.text_primary));
            ui.add_space(8.0);
        };
        let mut open_name: Option<String> = None;
        let mut follow: Option<(String, Option<String>)> = None;

        egui::ScrollArea::vertical().id_salt("profile_page").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 10.0);
            ui.horizontal(|ui| {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(112.0), Sense::click());
                let tex = snap.settings.profile_avatar.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(t, _)| t);
                if let Some(tex) = tex {
                    paint_rounded_cover(ui.painter(), r, 56.0, Some(&tex), pal.card, pal.text_secondary);
                } else {
                    ui.painter().circle_filled(r.center(), 56.0, pal.card);
                    let initial = snap.settings.profile_name.chars().next().unwrap_or('M').to_uppercase().to_string();
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(42.0), pal.text_primary);
                }
                if resp.on_hover_text("Change photo").clicked() {
                    let old = snap.settings.profile_avatar.clone();
                    let p = self.player.clone();
                    let covers = self.covers.clone();
                    let egui_ctx = ctx.clone();
                    std::thread::spawn(move || {
                        if let Some(img) = run_win_open_image_dialog("Choose Profile Picture") {
                            if let Some(o) = old {
                                covers.evict(&o);
                            }
                            let path = img.to_string_lossy().into_owned();
                            covers.evict(&path);
                            p.update_settings_with(|st| st.profile_avatar = Some(path));
                            egui_ctx.request_repaint();
                        }
                    });
                }
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    if editing {
                        let mut name = snap.settings.profile_name.clone();
                        if ui.add(egui::TextEdit::singleline(&mut name).hint_text("Your name").char_limit(40).desired_width(320.0)).changed() {
                            self.player.update_settings_with(|s| s.profile_name = name);
                        }
                        let mut about = bio.clone();
                        if ui.add(egui::TextEdit::multiline(&mut about).hint_text("About me: favourite music, what you are into...").char_limit(300).desired_rows(3).desired_width(320.0)).changed() {
                            self.player.update_settings_with(|s| {
                                s.extra.insert("profileBio".into(), about.into());
                            });
                        }
                    } else {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(&snap.settings.profile_name).strong().size(30.0).color(pal.text_primary)).truncate());
                        let text = if bio.trim().is_empty() { "Press Edit profile to write something about you." } else { bio.as_str() };
                        ui.add(egui::Label::new(RichText::new(text).size(13.5).color(pal.text_secondary)).wrap());
                    }
                    ui.label(
                        RichText::new(format!(
                            "{} liked songs  ·  {} following  ·  {} playlists",
                            liked.len(),
                            snap.followed_artists.len(),
                            snap.playlists.len()
                        ))
                        .size(12.5)
                        .color(pal.text_primary),
                    );
                    ui.add_space(4.0);
                    if pill_btn(ui, if editing { "Done" } else { "Edit profile" }, editing, pal).clicked() {
                        editing = !editing;
                    }
                });
            });

            section(ui, "Liked songs");
            if liked.is_empty() {
                ui.label(RichText::new("Press the heart on a song and it shows up here.").color(pal.text_secondary));
            } else {
                for (idx, t) in liked.iter().enumerate().take(6) {
                    self.draw_track_row(ui, ctx, snap, pal, now_s, "profile_likes", t, &liked, idx, None);
                }
                if liked.len() > 6 && pill_btn(ui, &format!("Show all {}", liked.len()), false, pal).clicked() {
                    self.collection = Some(CollectionKind::Favorites);
                }
            }

            section(ui, "Following");
            if snap.followed_artists.is_empty() {
                ui.label(RichText::new("You are not following anyone yet.").color(pal.text_secondary));
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(14.0, 14.0);
                for fa in &snap.followed_artists {
                    let photo = fa.photo.clone().or_else(|| cover_of(&fa.name));
                    let (open, toggle) = self.profile_person(ui, ctx, pal, &fa.name, photo.as_deref(), true);
                    if open {
                        open_name = Some(fa.name.clone());
                    }
                    if toggle {
                        follow = Some((fa.name.clone(), photo));
                    }
                }
            });

            // Whoever you have been listening to and do not follow yet.
            let mut suggested: Vec<(String, Option<String>)> = Vec::new();
            for t in snap.recently_played.iter().chain(liked.iter()) {
                let name = t.artist.split(", ").next().unwrap_or("").trim();
                if name.is_empty()
                    || name == "YouTube Artist"
                    || suggested.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
                    || snap.followed_artists.iter().any(|a| a.name.eq_ignore_ascii_case(name))
                {
                    continue;
                }
                suggested.push((name.to_string(), t.cover_url.clone()));
                if suggested.len() == 8 {
                    break;
                }
            }
            if !suggested.is_empty() {
                section(ui, "People to follow");
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(14.0, 14.0);
                    for (name, photo) in &suggested {
                        let (open, toggle) = self.profile_person(ui, ctx, pal, name, photo.as_deref(), false);
                        if open {
                            open_name = Some(name.clone());
                        }
                        if toggle {
                            follow = Some((name.clone(), photo.clone()));
                        }
                    }
                });
            }

            if !snap.playlists.is_empty() {
                section(ui, "Your playlists");
                ui.horizontal_wrapped(|ui| {
                    for pl in &snap.playlists {
                        if pill_btn(ui, &format!("{}  ·  {}", pl.name, pl.track_ids.len()), false, pal).clicked() {
                            self.collection = Some(CollectionKind::Playlist(pl.id.clone()));
                        }
                    }
                });
            }
            ui.add_space(24.0);
        });

        ctx.data_mut(|d| d.insert_temp(edit_id, editing));
        if let Some((name, photo)) = follow {
            let on = self.player.toggle_follow_artist(&name, photo);
            self.show_toast(if on { format!("Following {name}") } else { format!("Unfollowed {name}") }, now_s as f64);
        }
        if let Some(name) = open_name {
            self.open_artist(&name, ctx);
        }
    }

    /// Round picture, name and Follow button. Returns (open their page, toggle follow).
    fn profile_person(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        name: &str,
        photo: Option<&str>,
        following: bool,
    ) -> (bool, bool) {
        let mut out = (false, false);
        // A fixed cell keeps every picture in a row at the same height.
        let (cell, _) = ui.allocate_exact_size(Vec2::new(108.0, 154.0), Sense::hover());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(cell).layout(Layout::top_down(Align::Center)));
        {
            let ui = &mut child;
            ui.set_max_width(108.0);
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(88.0), Sense::click());
            let tex = if ui.is_rect_visible(r) { photo.and_then(|u| self.covers.get(ctx, u)).map(|(t, _)| t) } else { None };
            paint_rounded_cover(ui.painter(), r, 44.0, tex.as_ref(), pal.card, pal.text_secondary);
            if resp.hovered() {
                ui.painter().circle_stroke(r.center(), 44.0, Stroke::new(2.0_f32, pal.highlight));
            }
            out.0 = resp.on_hover_text(format!("Open {name}'s page")).clicked();
            ui.add(egui::Label::new(RichText::new(name).strong().size(12.5).color(pal.text_primary)).truncate());
            out.1 = pill_btn(ui, if following { "Following" } else { "+ Follow" }, following, pal).clicked();
        }
        out
    }

    fn draw_settings(&mut self, ui: &mut Ui, snap: &UiSnapshot, pal: &ThemePalette) {
        // Settings Menu Grid (exact 8 cards matching SettingsView.tsx:215-224;
        // selected section opens in render_modals via egui::Modal with dimmed backdrop)
        let lang = snap.settings.language.as_str();
        let cur_lang_name = LANGUAGES
            .iter()
            .find(|l| l.code == lang)
            .map(|l| l.native_name)
            .unwrap_or("English");

        let cards: [(SettingsSection, Icon, &str, String); 8] = [
            (SettingsSection::Language, Icon::Languages, "Language", cur_lang_name.to_string()),
            (SettingsSection::Personalisation, Icon::Palette, "Personalisation", "Theme, colours, album art, background".into()),
            (SettingsSection::Content, Icon::Library, "Content", "Sorting and what you see".into()),
            (SettingsSection::Playback, Icon::Play, "Music & Playback", "Crossfade, equalizer, alarm, sync, stats".into()),
            (SettingsSection::Downloads, Icon::Download, "Download", "Quality, auto and smart downloads".into()),
            (SettingsSection::Backup, Icon::History, "Backup & Restore", "Keep your library safe".into()),
            (SettingsSection::Misc, Icon::Sliders, "Misc", "Tray, Discord, SMTC & shortcuts".into()),
            (SettingsSection::Info, Icon::Info, "App Info", "Version and build".into()),
        ];

        // An open section takes over the middle column; X (or Esc) goes back to the list.
        if let Some(sec) = self.settings_section {
            let Some((_, ico, label, hint)) = cards.iter().find(|c| c.0 == sec) else {
                self.settings_section = None;
                return;
            };
            ui.horizontal(|ui| {
                if icon_btn(ui, "settings_page_close", Icon::Close, 36.0, 18.0, pal.text_primary, pal.card)
                    .on_hover_text("Close (Esc)")
                    .clicked()
                {
                    self.settings_section = None;
                }
                ui.add_space(6.0);
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                ui.painter().rect_filled(ir, CornerRadius::same(11), pal.card);
                icons::paint(ui.painter(), *ico, ir.center(), 19.0, pal.highlight);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(i18n::tr(lang, label)).strong().size(24.0).color(pal.text_primary));
                    ui.label(RichText::new(hint).size(12.0).color(pal.text_secondary));
                });
            });
            ui.add_space(8.0);
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt(("settings_page", *label))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(8.0);
                    ui.set_max_width(ui.available_width().min(880.0) - 8.0);
                    self.draw_settings_section_body(ui, snap, pal, sec);
                    ui.add_space(24.0);
                });
            return;
        }

        ui.horizontal(|ui| {
            if icon_btn(ui, "settings_main_close", Icon::Close, 34.0, 17.0, pal.text_primary, pal.card)
                .on_hover_text("Close Settings")
                .clicked()
            {
                self.go_nav_section(NavSection::Home);
            }
            ui.add_space(6.0);
            ui.label(RichText::new(i18n::tr(lang, "Settings")).strong().size(28.0).color(pal.text_primary));
        });
        ui.add_space(14.0);

        egui::ScrollArea::vertical().id_salt("settings_menu_scroll").show(ui, |ui| {
            let prof_w = ui.available_width().clamp(260.0, 880.0);
            let (pr, presp) = ui.allocate_exact_size(Vec2::new(prof_w, 78.0), Sense::click());
            ui.painter().rect_filled(pr, CornerRadius::same(16), if presp.hovered() { pal.card } else { pal.surface });
            ui.painter().rect_stroke(
                pr,
                CornerRadius::same(16),
                Stroke::new(1.0_f32, if presp.hovered() { pal.highlight } else { with_alpha(pal.border, 150) }),
                egui::StrokeKind::Inside,
            );
            let av_c = Pos2::new(pr.left() + 42.0, pr.center().y);
            let av_r = Rect::from_center_size(av_c, Vec2::splat(52.0));
            let av_tex = snap.settings.profile_avatar.as_deref().and_then(|u| self.covers.get(ui.ctx(), u)).map(|(t, _)| t);
            if let Some(tex) = av_tex {
                paint_rounded_cover(ui.painter(), av_r, 26.0, Some(&tex), pal.card, pal.text_secondary);
            } else {
                ui.painter().circle_filled(av_c, 26.0, pal.card);
                let initial = snap.settings.profile_name.chars().next().unwrap_or('M').to_ascii_uppercase().to_string();
                ui.painter().text(av_c, egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(20.0), pal.text_primary);
            }
            ui.painter().text(Pos2::new(pr.left() + 82.0, pr.center().y - 9.0), egui::Align2::LEFT_CENTER, &snap.settings.profile_name, egui::FontId::proportional(17.5), pal.text_primary);
            ui.painter().text(Pos2::new(pr.left() + 82.0, pr.center().y + 11.0), egui::Align2::LEFT_CENTER, "Profile, theme and colours", egui::FontId::proportional(13.0), pal.text_secondary);
            icons::paint(ui.painter(), Icon::ChevronRight, Pos2::new(pr.right() - 22.0, pr.center().y), 16.0, pal.text_secondary);
            if presp.clicked() {
                self.settings_section = Some(SettingsSection::Personalisation);
            }

            ui.add_space(10.0);
            let mut offline_top = self.player.manual_offline_only();
            egui::Frame::NONE
                .fill(pal.surface)
                .stroke(Stroke::new(
                    1.0_f32,
                    if offline_top {
                        Color32::from_rgba_unmultiplied(251, 191, 36, 150)
                    } else {
                        with_alpha(pal.border, 140)
                    },
                ))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::symmetric(12, 4))
                .show(ui, |ui| {
                    ui.set_max_width((prof_w - 24.0).max(240.0));
                    if setting_switch_row(
                        ui,
                        "sw_offline_main_settings",
                        i18n::tr(lang, "Offline Mode"),
                        "Play only downloaded & local songs; pause online requests",
                        &mut offline_top,
                        pal,
                    ) {
                        self.player.set_offline_only(offline_top);
                        let now_s = ui.ctx().input(|i| i.time);
                        self.show_toast(
                            if offline_top {
                                "Offline Mode enabled — showing downloaded & local tracks."
                            } else {
                                "Offline Mode disabled — streaming restored."
                            },
                            now_s,
                        );
                    }
                });

            ui.add_space(14.0);
            let cols = if prof_w > 540.0 { 2 } else { 1 };
            let card_w = if cols == 2 { (prof_w - 12.0) * 0.5 } else { prof_w };

            for pair in cards.chunks(cols) {
                ui.horizontal(|ui| {
                    for (i, (sec, ico, label, hint)) in pair.iter().enumerate() {
                        let active = self.settings_section == Some(*sec);
                        let (cr, resp) = ui.allocate_exact_size(Vec2::new(card_w, 76.0), Sense::click());
                        ui.painter().rect_filled(cr, CornerRadius::same(16), if resp.hovered() || active { pal.card } else { pal.surface });
                        ui.painter().rect_stroke(
                            cr,
                            CornerRadius::same(16),
                            Stroke::new(
                                1.0_f32,
                                if active || resp.hovered() { pal.highlight } else { with_alpha(pal.border, 140) },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        let box_r = Rect::from_center_size(Pos2::new(cr.left() + 34.0, cr.center().y), Vec2::splat(38.0));
                        ui.painter().rect_filled(box_r, CornerRadius::same(11), if active { pal.highlight } else { pal.card });
                        icons::paint(ui.painter(), *ico, box_r.center(), 18.0, if active { pal.text_inverse } else { pal.highlight });
                        ui.painter().text(Pos2::new(cr.left() + 66.0, cr.center().y - 9.0), egui::Align2::LEFT_CENTER, i18n::tr(lang, label), egui::FontId::proportional(15.0), pal.text_primary);
                        ui.painter().text(Pos2::new(cr.left() + 66.0, cr.center().y + 10.0), egui::Align2::LEFT_CENTER, hint, egui::FontId::proportional(12.0), pal.text_secondary);
                        icons::paint(ui.painter(), Icon::ChevronRight, Pos2::new(cr.right() - 20.0, cr.center().y), 15.0, pal.text_secondary);
                        if resp.clicked() {
                            self.settings_section = Some(*sec);
                        }
                        if i + 1 < pair.len() {
                            ui.add_space(12.0);
                        }
                    }
                });
                ui.add_space(10.0);
            }
        });
    }

    fn draw_settings_section_body(&mut self, ui: &mut Ui, snap: &UiSnapshot, pal: &ThemePalette, sec: SettingsSection) {
        let lang = snap.settings.language.as_str();
        match sec {
            SettingsSection::Language => {
                ui.label(RichText::new("APP LANGUAGE").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                for l in LANGUAGES {
                    let selected = snap.settings.language == l.code;
                    let rw = ui.available_width().max(260.0);
                    let row_h = if l.native_name != l.english_name { 50.0 } else { 42.0 };
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, row_h), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(8), with_alpha(pal.card, 120));
                    }
                    if l.native_name != l.english_name {
                        ui.painter().text(Pos2::new(r.left() + 8.0, r.center().y - 8.0), egui::Align2::LEFT_CENTER, l.native_name, egui::FontId::proportional(14.5), pal.text_primary);
                        ui.painter().text(Pos2::new(r.left() + 8.0, r.center().y + 10.0), egui::Align2::LEFT_CENTER, l.english_name, egui::FontId::proportional(11.5), pal.text_secondary);
                    } else {
                        ui.painter().text(Pos2::new(r.left() + 8.0, r.center().y), egui::Align2::LEFT_CENTER, l.native_name, egui::FontId::proportional(14.5), pal.text_primary);
                    }
                    if selected {
                        icons::paint(ui.painter(), Icon::Check, Pos2::new(r.right() - 16.0, r.center().y), 16.0, pal.highlight);
                    }
                    ui.painter().line_segment([Pos2::new(r.left() + 4.0, r.bottom()), Pos2::new(r.right() - 4.0, r.bottom())], Stroke::new(1.0_f32, with_alpha(pal.border, 110)));
                    if resp.clicked() {
                        let code = l.code.to_string();
                        self.last_lang = code.clone();
                        install_system_fonts_for_config(
                            ui.ctx(),
                            &code,
                            &self.last_font_style,
                            self.loaded_script_fonts,
                        );
                        self.player.update_settings_with(|s| s.language = code);
                    }
                }
                ui.add_space(10.0);
                ui.label(RichText::new("Song titles, artists and lyrics stay in their own language.").size(12.0).color(pal.text_secondary));
            }
            SettingsSection::Personalisation => {
                let mut light = pal.is_light();
                if setting_switch_row(ui, "sw_light_mode", "Light mode", "A bright background with dark text", &mut light, pal) {
                    let id = if light { "snow-light" } else { "black-white" };
                    self.player.update_settings_with(|s| {
                        s.theme = id.to_string();
                        s.use_custom_colors = false;
                    });
                }
                ui.add_space(10.0);

                // A grid of small app mock-ups, each painted in its own theme.
                let gap = 12.0;
                let avail = ui.available_width().max(260.0);
                let cols = (((avail + gap) / (180.0 + gap)).floor() as usize).max(1);
                let card_w = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
                for (heading, want_light) in [("LIGHT THEMES", true), ("DARK THEMES", false)] {
                    ui.label(RichText::new(heading).size(12.0).strong().color(pal.text_secondary));
                    ui.add_space(6.0);
                    let group: Vec<&ThemePalette> = THEMES.iter().filter(|t| t.is_light() == want_light).collect();
                    for row in group.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for &th in row {
                                let selected = snap.settings.theme == th.id && !snap.settings.use_custom_colors;
                                if theme_preview_card(ui, th, card_w, selected, pal).clicked() {
                                    self.player.update_settings_with(|s| {
                                        s.theme = th.id.to_string();
                                        s.use_custom_colors = false;
                                    });
                                }
                            }
                        });
                        ui.add_space(gap - ui.spacing().item_spacing.y);
                    }
                    ui.add_space(8.0);
                }

                ui.add_space(16.0);
                ui.label(RichText::new(i18n::tr(lang, "Background Animation").to_uppercase()).size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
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
                        ("fireflies", "Fireflies"),
                        ("waves", "Neon Waves"),
                        ("pulse", "Sonic Pulse"),
                    ] {
                        if pill_btn(ui, lbl, snap.settings.background_animation == id, pal).clicked() {
                            self.player.update_settings_with(|s| s.background_animation = id.into());
                        }
                    }
                });

                ui.add_space(12.0);
                ui.label(RichText::new("ANIMATION INTENSITY & MOTION").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for &(id, lbl) in &[("calm", "Calm"), ("normal", "Normal"), ("vivid", "Vivid")] {
                        if pill_btn(ui, lbl, snap.settings.animation_speed == id, pal).clicked() {
                            self.player.update_settings_with(|s| s.animation_speed = id.into());
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new("NOW PLAYING ARTWORK STYLE").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for &(id, lbl) in &[("rounded", "Rounded Cover"), ("vinyl", "Spinning Vinyl"), ("float", "Floating Glow")] {
                        let cur = snap.settings.now_playing_art_style.as_str();
                        if pill_btn(ui, lbl, cur == id, pal).clicked() {
                            self.square_cover_art = id == "rounded";
                            self.player.update_settings_with(|s| s.now_playing_art_style = id.into());
                        }
                    }
                });
                ui.add_space(4.0);
                let mut red_m = snap.settings.reduced_motion;
                if setting_switch_row(ui, "sw_reduce_motion", "Reduce motion", "Pause decorative animations and visualizers", &mut red_m, pal) {
                    self.player.update_settings_with(|s| s.reduced_motion = red_m);
                }

                ui.add_space(16.0);
                ui.label(RichText::new("FONT STYLE").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for &(id, lbl) in &[("sans", "Sans"), ("mono", "Mono"), ("serif", "Serif")] {
                        if pill_btn(ui, lbl, snap.settings.font_style == id, pal).clicked() {
                            self.player.update_settings_with(|s| s.font_style = id.into());
                        }
                    }
                });

                ui.add_space(16.0);
                ui.label(RichText::new("ICON & LIST SIZE").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for &(id, lbl) in &[("compact", "Compact (Small Icons)"), ("standard", "Standard"), ("large", "Large")] {
                        let cur = if snap.settings.compact_view { "compact" } else { snap.settings.icon_size.as_str() };
                        if pill_btn(ui, lbl, cur == id, pal).clicked() {
                            self.player.update_settings_with(|s| {
                                s.icon_size = id.into();
                                s.compact_view = id == "compact";
                            });
                        }
                    }
                });
                ui.add_space(4.0);
                let mut compact_on = snap.settings.compact_view || snap.settings.icon_size == "compact";
                if setting_switch_row(ui, "sw_compact_pers", "Compact track lists", "Higher density layout", &mut compact_on, pal) {
                    self.player.update_settings_with(|s| {
                        s.compact_view = compact_on;
                        s.icon_size = if compact_on { "compact".into() } else { "standard".into() };
                    });
                }

                ui.add_space(14.0);
                ui.label(RichText::new("PROFILE").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(8.0);
                let mut pname = snap.settings.profile_name.clone();
                ui.horizontal(|ui| {
                    let av_tex = snap.settings.profile_avatar.as_deref().and_then(|u| self.covers.get(ui.ctx(), u)).map(|(t, _)| t);
                    let (av_r, av_resp) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::click());
                    if let Some(tex) = av_tex {
                        paint_rounded_cover(ui.painter(), av_r, 26.0, Some(&tex), pal.card, pal.text_secondary);
                    } else {
                        ui.painter().circle_filled(av_r.center(), 26.0, pal.card);
                        ui.painter().circle_stroke(av_r.center(), 26.0, Stroke::new(1.0_f32, pal.border));
                        let initial = snap.settings.profile_name.chars().next().unwrap_or('M').to_ascii_uppercase().to_string();
                        ui.painter().text(av_r.center(), egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(19.0), pal.text_primary);
                    }
                    if av_resp.hovered() {
                        ui.painter().circle_filled(av_r.center(), 26.0, Color32::from_black_alpha(120));
                        icons::paint(ui.painter(), Icon::ImagePlus, av_r.center(), 18.0, Color32::WHITE);
                    }
                    let pick_av = av_resp.on_hover_text("Change avatar").clicked();
                    ui.add_space(6.0);
                    if ui.add(egui::TextEdit::singleline(&mut pname).hint_text("Your name").desired_width(240.0)).changed() {
                        self.player.update_settings_with(|s| s.profile_name = pname);
                    }
                    if pick_av || pill_btn(ui, "Avatar...", false, pal).clicked() {
                        let old = snap.settings.profile_avatar.clone();
                        let p = self.player.clone();
                        let covers = self.covers.clone();
                        let egui_ctx = ui.ctx().clone();
                        std::thread::spawn(move || {
                            if let Some(img) = run_win_open_image_dialog("Choose Profile Picture") {
                                if let Some(o) = old { covers.evict(&o); }
                                let s = img.to_string_lossy().into_owned();
                                covers.evict(&s);
                                p.update_settings_with(|st| st.profile_avatar = Some(s));
                                egui_ctx.request_repaint();
                            }
                        });
                    }
                    if snap.settings.profile_avatar.is_some() && pill_btn(ui, "Reset", false, pal).clicked() {
                        if let Some(ref o) = snap.settings.profile_avatar { self.covers.evict(o); }
                        self.player.update_settings_with(|s| s.profile_avatar = None);
                    }
                });

                ui.add_space(16.0);
                ui.label(RichText::new("ALBUM ART").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                let mut art_colors = snap.settings.album_art_colors.unwrap_or(true);
                if setting_switch_row(ui, "sw_art_colors", "Colors from album art", "Now Playing, the mini player and the PC player take the cover's colors", &mut art_colors, pal) {
                    self.player.update_settings_with(|s| s.album_art_colors = Some(art_colors));
                }
                let mut art_accent = snap.settings.album_art_accent.unwrap_or(false);
                if setting_switch_row(ui, "sw_art_accent", "Album art as accent", "Buttons and highlights follow the song that is playing", &mut art_accent, pal) {
                    self.player.update_settings_with(|s| s.album_art_accent = Some(art_accent));
                }
                let mut glass = snap.settings.liquid_glass.unwrap_or(false);
                if setting_switch_row(ui, "sw_glass", "Liquid Glass", "See-through frosted glass over the song's cover", &mut glass, pal) {
                    self.player.update_settings_with(|s| s.liquid_glass = Some(glass));
                }

                ui.add_space(12.0);
                ui.label(RichText::new("VISUALIZER STYLE").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for &(id, lbl) in &[
                        ("off", "Off"),
                        ("bars", "Frequency Bars"),
                        ("mirror", "Mirror EQ + Peaks"),
                        ("wave", "Waveform"),
                        ("pulse", "Sonic Pulse"),
                        ("ring", "Vinyl Halo Ring"),
                        ("orbit", "Orbit Satellites"),
                    ] {
                        if pill_btn(ui, lbl, snap.settings.visualizer_mode == id, pal).clicked() {
                            self.player.update_settings_with(|s| s.visualizer_mode = id.into());
                        }
                    }
                });

                ui.add_space(14.0);
                ui.label(RichText::new("CUSTOM COLORS").size(12.0).strong().color(pal.text_secondary));
                let mut custom_cols = snap.settings.use_custom_colors;
                if setting_switch_row(ui, "sw_custom_cols", "Use custom colors", "Pick your own accent & background hex colors", &mut custom_cols, pal) {
                    self.player.update_settings_with(|s| s.use_custom_colors = custom_cols);
                }
                if custom_cols {
                    let mut acc = snap.settings.custom_accent.clone();
                    let mut bg = snap.settings.custom_background.clone();
                    ui.horizontal(|ui| {
                        ui.label("Accent:");
                        if ui.add(egui::TextEdit::singleline(&mut acc).desired_width(90.0)).changed() {
                            self.player.update_settings_with(|s| s.custom_accent = acc);
                        }
                        for &preset_hex in &["#8b5cf6", "#38bdf8", "#fb7185", "#34d399", "#fbbf24", "#ffffff"] {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 9.0, hex_color(preset_hex));
                            if resp.clicked() {
                                self.player.update_settings_with(|s| s.custom_accent = preset_hex.into());
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Background:");
                        if ui.add(egui::TextEdit::singleline(&mut bg).desired_width(90.0)).changed() {
                            self.player.update_settings_with(|s| s.custom_background = bg);
                        }
                    });
                }

                ui.add_space(14.0);
                ui.label(RichText::new("BACKGROUND & TRANSPARENCY").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if pill_btn(ui, "Upload Background...", false, pal).clicked() {
                        let old = snap.settings.background_image.clone();
                        let p = self.player.clone();
                        let covers = self.covers.clone();
                        let egui_ctx = ui.ctx().clone();
                        std::thread::spawn(move || {
                            if let Some(img) = run_win_open_image_dialog("Choose Background Wallpaper") {
                                if let Some(o) = old { covers.evict(&o); }
                                let s = img.to_string_lossy().into_owned();
                                covers.evict(&s);
                                p.update_settings_with(|st| st.background_image = Some(s));
                                egui_ctx.request_repaint();
                            }
                        });
                    }
                    if snap.settings.background_image.is_some() {
                        if pill_btn(ui, "Remove", false, pal).clicked() {
                            if let Some(ref o) = snap.settings.background_image { self.covers.evict(o); }
                            self.player.update_settings_with(|s| s.background_image = None);
                        }
                        let mut op = snap.settings.overlay_transparency;
                        ui.label("Transparency:");
                        if ui.add(egui::Slider::new(&mut op, 0.0..=0.85).step_by(0.05)).changed() {
                            self.player.update_settings_with(|s| s.overlay_transparency = op);
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Supports static images (PNG/JPG/WebP) and animated .gif wallpapers.")
                        .size(11.5)
                        .color(pal.text_secondary),
                );
            }
            SettingsSection::Content => {
                ui.label(RichText::new("DEFAULT LIBRARY SORTING").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for &(id, lbl) in &[("title", "Title"), ("artist", "Artist"), ("addedAt", "Date Added")] {
                        if pill_btn(ui, lbl, snap.settings.sort_by == id, pal).clicked() {
                            self.player.update_settings_with(|s| s.sort_by = id.into());
                        }
                    }
                });
                ui.add_space(14.0);
                ui.label(RichText::new("LIBRARY ICON & LIST SIZE").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for &(id, lbl) in &[("compact", "Small Icons (40px)"), ("standard", "Standard Icons (56px)"), ("large", "Large Icons (64px)")] {
                        let cur = if snap.settings.compact_view { "compact" } else { snap.settings.icon_size.as_str() };
                        if pill_btn(ui, lbl, cur == id, pal).clicked() {
                            self.player.update_settings_with(|s| {
                                s.icon_size = id.into();
                                s.compact_view = id == "compact";
                            });
                        }
                    }
                });
                ui.add_space(12.0);
                ui.label(RichText::new("STARTUP TAB").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for &(id, lbl) in &[("home", "Home"), ("search", "Search"), ("library", "Library")] {
                        if pill_btn(ui, lbl, snap.settings.startup_tab == id, pal).clicked() {
                            self.player.update_settings_with(|s| s.startup_tab = id.into());
                        }
                    }
                });
                ui.add_space(12.0);
                // Connected engines status matching SettingsView.tsx:621-656
                ui.add_space(12.0);
                for (title, sub) in [
                    ("YouTube Music engine", "Search, streams & downloads"),
                    ("Invidious mirrors", "Backup stream sources"),
                ] {
                    let rw = ui.available_width().max(260.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 52.0), Sense::hover());
                    ui.painter().text(Pos2::new(r.left() + 6.0, r.center().y - 8.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.5), pal.text_primary);
                    ui.painter().text(Pos2::new(r.left() + 6.0, r.center().y + 10.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(12.0), pal.text_secondary);
                    let badge = Rect::from_min_max(Pos2::new(r.right() - 94.0, r.center().y - 12.0), Pos2::new(r.right() - 6.0, r.center().y + 12.0));
                    ui.painter().rect_filled(badge, CornerRadius::same(6), pal.highlight);
                    ui.painter().text(badge.center(), egui::Align2::CENTER_CENTER, "CONNECTED", egui::FontId::proportional(10.5), pal.text_inverse);
                    ui.painter().line_segment([Pos2::new(r.left() + 4.0, r.bottom()), Pos2::new(r.right() - 4.0, r.bottom())], Stroke::new(1.0_f32, with_alpha(pal.border, 90)));
                }

                if !snap.hidden_artists.is_empty() {
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Hidden artists").size(14.5).color(pal.text_primary));
                            ui.label(RichText::new(format!("{} removed from your Artists tab", snap.hidden_artists.len())).size(12.0).color(pal.text_secondary));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if pill_btn(ui, "Restore", false, pal).clicked() {
                                self.player.restore_hidden_artists();
                            }
                        });
                    });
                }

                ui.add_space(14.0);
                ui.label(RichText::new("YOUTUBE DATA API KEY").size(12.0).strong().color(pal.text_secondary));
                ui.label(RichText::new("Optional: verifies alternate uploads are embeddable. Stored only on this device.").size(12.0).color(pal.text_secondary));
                ui.add_space(6.0);
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.yt_api_key_buf)
                            .password(true)
                            .hint_text("Paste an API key (optional)")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    self.player.set_youtube_data_api_key(&self.yt_api_key_buf);
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Restrict the key to YouTube Data API v3. This never bypasses age restrictions.").size(11.0).color(pal.text_secondary));
            }
            SettingsSection::Playback => {
                let mut auto_next = snap.settings.auto_play_next;
                if setting_switch_row(ui, "sw_auto_next", "Auto-play next", "Continue to the next song automatically", &mut auto_next, pal) {
                    self.player.update_settings_with(|s| s.auto_play_next = auto_next);
                }
                let mut norm = snap.settings.normalize_volume.unwrap_or(false);
                if setting_switch_row(ui, "sw_norm", "Normalize loudness", "Keep track volume consistent between songs", &mut norm, pal) {
                    self.player.update_settings_with(|s| s.normalize_volume = Some(norm));
                }
                ui.add_space(10.0);
                let mut cf = snap.settings.crossfade_seconds.unwrap_or(0.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(format!(
                            "{} • {}",
                            i18n::tr(lang, "Crossfade"),
                            if cf >= 1.0 { format!("{:.0} s", cf) } else { "Off".into() }
                        )).size(14.5).color(pal.text_primary));
                        ui.label(RichText::new("Blend each song seamlessly into the next").size(12.0).color(pal.text_secondary));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Slider::new(&mut cf, 0.0..=12.0).step_by(1.0).suffix("s")).changed() {
                            self.player.update_settings_with(|s| s.crossfade_seconds = Some(cf));
                        }
                    });
                });
                let mut gapless = self.player.gapless_playback();
                if setting_switch_row(
                    ui,
                    "sw_gapless_pb",
                    i18n::tr(lang, "Gapless Playback"),
                    "Eliminate silence between consecutive tracks when Crossfade is Off",
                    &mut gapless,
                    pal,
                ) {
                    self.player.set_gapless_playback(gapless);
                }

                // Tool Cards matching SettingsView.tsx:709-800 (crisp icon tiles, zero empty cover boxes)
                ui.add_space(14.0);
                let al_cfg = self.player.alarm_config();
                let al_sub = al_cfg
                    .describe_next()
                    .map(|s| format!("Next alarm: {s}"))
                    .unwrap_or_else(|| "Wake up to your music".into());
                if settings_tool_card(ui, "set_alarm_row", Icon::AlarmClock, "Alarm", &al_sub, None, pal).clicked() {
                    self.open_alarm_modal();
                }
                ui.add_space(8.0);
                if settings_tool_card(ui, "set_stats_row", Icon::BarChart, "Listening stats", "Minutes, top artists and streaks", None, pal).clicked() {
                    self.stats_modal_open = true;
                }
                ui.add_space(8.0);
                if settings_tool_card(ui, "set_sync_pb_row", Icon::Smartphone, "Sync with another device", "Move playlists, likes and history by code or file", None, pal).clicked() {
                    self.open_device_sync_modal();
                }
                ui.add_space(8.0);
                if settings_tool_card(ui, "set_health_row", Icon::Activity, "Playback health", "See which sources are working", None, pal).clicked() {
                    self.health_modal_open = true;
                }
                ui.add_space(8.0);
                let eq_sub = if snap.settings.equalizer.enabled {
                    format!("Enabled • {}", snap.settings.equalizer.preset.to_ascii_uppercase())
                } else {
                    "Bypassed".into()
                };
                if settings_tool_card(ui, "set_eq_row", Icon::Sliders, "Equalizer & Sound FX", &eq_sub, Some("Tune"), pal).clicked() {
                    self.eq_modal_open = true;
                }

                ui.add_space(16.0);
                ui.label(RichText::new("SLEEP TIMER").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for (mins, lbl) in [(0, "Off"), (15, "15 min"), (30, "30 min"), (60, "60 min"), (-1, "End of song")] {
                        let act = snap.settings.sleep_timer_minutes == mins;
                        if pill_btn(ui, lbl, act, pal).clicked() {
                            let next = if act && mins != 0 { 0 } else { mins };
                            self.player.set_sleep_timer(next);
                        }
                    }
                });
                if let Some(ref sl) = snap.sleep_label {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("Active: {sl}")).size(12.5).color(pal.highlight));
                }

                ui.add_space(14.0);
                let mut cur_speed = self.pending_speed_slider.unwrap_or(snap.settings.playback_speed);
                ui.label(
                    RichText::new(format!(
                        "{} • {cur_speed:.2}×",
                        i18n::tr(lang, "Playback Speed").to_uppercase()
                    ))
                    .size(12.0)
                    .strong()
                    .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for &(sp, lbl) in &[(0.5f32, "0.5×"), (0.75, "0.75×"), (1.0, "1.0×"), (1.25, "1.25×"), (1.5, "1.5×"), (2.0, "2.0×")] {
                        if pill_btn(ui, lbl, (snap.settings.playback_speed - sp).abs() < 0.02, pal).clicked() {
                            self.pending_speed_slider = None;
                            self.player.update_settings_with(|s| s.playback_speed = sp);
                        }
                    }
                });
                ui.add_space(6.0);
                let sp_resp = ui.add(
                    egui::Slider::new(&mut cur_speed, 0.5..=2.0)
                        .step_by(0.05)
                        .suffix("×")
                        .text("Fine speed"),
                );
                if sp_resp.changed() {
                    let snapped = (cur_speed * 20.0).round() / 20.0;
                    if sp_resp.dragged() {
                        self.pending_speed_slider = Some(snapped);
                    } else {
                        self.pending_speed_slider = None;
                        self.player.update_settings_with(|s| s.playback_speed = snapped);
                    }
                }
                if sp_resp.drag_stopped() {
                    if let Some(snapped) = self.pending_speed_slider.take() {
                        self.player.update_settings_with(|s| s.playback_speed = snapped);
                    }
                }
                let mut keep_pitch = self.player.preserve_pitch();
                if setting_switch_row(
                    ui,
                    "sw_preserve_pitch_pb",
                    i18n::tr(lang, "Preserve Vocal Pitch"),
                    "Keep natural voice pitch at any playback speed (off = classic vinyl pitch-shift)",
                    &mut keep_pitch,
                    pal,
                ) {
                    self.player.set_preserve_pitch(keep_pitch);
                }

                ui.add_space(12.0);
                ui.label(
                    RichText::new(i18n::tr(lang, "Stereo Balance").to_uppercase())
                        .size(12.0)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(4.0);
                let mut bal = self.player.stereo_balance();
                let bal_lbl = if bal.abs() < 0.02 {
                    "Center".to_string()
                } else if bal < 0.0 {
                    format!("L {:.0}%", (-bal) * 100.0)
                } else {
                    format!("R {:.0}%", bal * 100.0)
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new("L").strong().size(12.0).color(pal.text_secondary));
                    let bal_resp = ui
                        .add(
                            egui::Slider::new(&mut bal, -1.0..=1.0)
                                .step_by(0.05)
                                .show_value(false),
                        )
                        .on_hover_text("Double-click to recenter");
                    ui.label(RichText::new("R").strong().size(12.0).color(pal.text_secondary));
                    ui.label(RichText::new(&bal_lbl).monospace().size(12.0).color(pal.highlight));
                    if bal_resp.double_clicked() {
                        self.player.set_stereo_balance(0.0);
                    } else if bal_resp.changed() {
                        let snapped = if bal.abs() < 0.03 { 0.0 } else { bal };
                        self.player.set_stereo_balance(snapped);
                    }
                    if bal.abs() >= 0.02 && pill_btn(ui, "Center", false, pal).clicked() {
                        self.player.set_stereo_balance(0.0);
                    }
                });
                let mut mono = self.player.mono_audio();
                if setting_switch_row(
                    ui,
                    "sw_mono_pb",
                    i18n::tr(lang, "Mono Audio"),
                    "Downmix left and right stereo channels equally to both ears",
                    &mut mono,
                    pal,
                ) {
                    self.player.set_mono_audio(mono);
                }
            }
            SettingsSection::Downloads => {
                let mut offline_dl = self.player.manual_offline_only();
                if setting_switch_row(
                    ui,
                    "sw_offline_dl",
                    i18n::tr(lang, "Offline Mode"),
                    "Show only downloaded & local songs and disable network streaming",
                    &mut offline_dl,
                    pal,
                ) {
                    self.player.set_offline_only(offline_dl);
                    let now_s = ui.ctx().input(|i| i.time);
                    self.show_toast(
                        if offline_dl {
                            "Offline Mode enabled."
                        } else {
                            "Offline Mode disabled."
                        },
                        now_s,
                    );
                }
                ui.add_space(10.0);
                ui.label(RichText::new("AUDIO QUALITY").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                for &(id, title, sub) in &[
                    ("high", "Original", "Best available source"),
                    ("medium", "Balanced", "Standard audio bitrate"),
                    ("low", "Data saver", "~50 kbps • ~1 MB/song"),
                ] {
                    let selected = snap.settings.download_quality == id;
                    let rw = ui.available_width().max(260.0);
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, 52.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(8), with_alpha(pal.card, 120));
                    }
                    ui.painter().text(Pos2::new(r.left() + 8.0, r.center().y - 8.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.5), pal.text_primary);
                    ui.painter().text(Pos2::new(r.left() + 8.0, r.center().y + 10.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(12.0), pal.text_secondary);
                    if selected {
                        icons::paint(ui.painter(), Icon::Check, Pos2::new(r.right() - 16.0, r.center().y), 16.0, pal.highlight);
                    }
                    ui.painter().line_segment([Pos2::new(r.left() + 4.0, r.bottom()), Pos2::new(r.right() - 4.0, r.bottom())], Stroke::new(1.0_f32, with_alpha(pal.border, 100)));
                    if resp.clicked() {
                        self.player.update_settings_with(|s| s.download_quality = id.into());
                    }
                }

                ui.add_space(10.0);
                let mb = snap.offline_bytes as f64 / (1024.0 * 1024.0);
                ui.label(RichText::new("Saved songs").size(14.5).color(pal.text_primary));
                ui.label(RichText::new(format!("{} songs on this device • {mb:.1} MB", snap.downloads.len())).size(12.5).color(pal.text_secondary));

                ui.add_space(14.0);
                ui.label(RichText::new("AUTO-DOWNLOAD").size(12.0).strong().color(pal.text_secondary));
                let mut auto_likes = snap.settings.auto_download_likes;
                if setting_switch_row(ui, "sw_autodl_likes", "Liked songs", "Download songs when you like them", &mut auto_likes, pal) {
                    self.player.update_settings_with(|s| s.auto_download_likes = auto_likes);
                }
                let mut wifi_only = snap.settings.auto_download_wifi_only;
                if setting_switch_row(ui, "sw_autodl_wifi", "Wi-Fi only", "Don't use metered connections for auto-downloads", &mut wifi_only, pal) {
                    self.player.update_settings_with(|s| s.auto_download_wifi_only = wifi_only);
                }
                ui.add_space(10.0);
                ui.label(RichText::new("STORAGE LIMIT").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for &(mb_lim, lbl) in &[(1024u64, "1 GB"), (2048, "2 GB"), (5120, "5 GB"), (10240, "10 GB"), (0, "No limit")] {
                        if pill_btn(ui, lbl, snap.settings.auto_download_limit_mb == mb_lim, pal).clicked() {
                            self.player.update_settings_with(|s| s.auto_download_limit_mb = mb_lim);
                        }
                    }
                });

                ui.add_space(16.0);
                ui.label(RichText::new(i18n::tr(lang, "Smart Downloads").to_uppercase()).size(12.0).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                let mut smart_on = snap.settings.smart_downloads;
                if setting_switch_row(ui, "sw_smart_dl", i18n::tr(lang, "Smart Downloads"), "Keep liked and most-played songs offline automatically", &mut smart_on, pal) {
                    self.player.update_settings_with(|s| s.smart_downloads = smart_on);
                    if smart_on {
                        self.player.run_smart_downloads();
                    }
                }
                if smart_on {
                    let mut smart_liked = snap.settings.smart_keep_liked;
                    if setting_switch_row(ui, "sw_smart_liked", "Prioritize liked songs", "Keep favorites at the front of smart queue", &mut smart_liked, pal) {
                        self.player.update_settings_with(|s| s.smart_keep_liked = smart_liked);
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("MOST PLAYED TO KEEP OFFLINE").size(11.5).color(pal.text_secondary));
                    ui.horizontal_wrapped(|ui| {
                        for &(top_n, lbl) in &[(0u32, "Off"), (25, "Top 25"), (50, "Top 50"), (100, "Top 100"), (200, "Top 200")] {
                            if pill_btn(ui, lbl, snap.settings.smart_top_played == top_n, pal).clicked() {
                                self.player.update_settings_with(|s| s.smart_top_played = top_n);
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("SMART STORAGE LIMIT").size(11.5).color(pal.text_secondary));
                    ui.horizontal_wrapped(|ui| {
                        for &(smb, lbl) in &[(500u64, "500 MB"), (1024, "1 GB"), (2048, "2 GB"), (5120, "5 GB")] {
                            if pill_btn(ui, lbl, snap.settings.smart_limit_mb == smb, pal).clicked() {
                                self.player.update_settings_with(|s| s.smart_limit_mb = smb);
                            }
                        }
                    });
                    ui.add_space(8.0);
                    if pill_btn(ui, "Run Smart Download Sync Now", true, pal).clicked() {
                        self.player.run_smart_downloads();
                    }
                }
                let smart_cnt = self.player.smart_download_count();
                if smart_cnt > 0 {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let clr_lbl = format!("{} ({smart_cnt})", i18n::tr(lang, "Clear Smart Downloads"));
                        if pill_btn(ui, &clr_lbl, false, pal)
                            .on_hover_text("Delete auto-downloaded tracks while preserving manual downloads")
                            .clicked()
                        {
                            let removed = self.player.clear_smart_downloads();
                            self.show_toast(
                                format!("Cleared {removed} smart-downloaded track(s)."),
                                ui.ctx().input(|i| i.time),
                            );
                        }
                    });
                }

                if !snap.playlists.is_empty() {
                    ui.add_space(14.0);
                    ui.label(RichText::new("PLAYLISTS TO KEEP DOWNLOADED").size(12.0).strong().color(pal.text_secondary));
                    for (pi, pl) in snap.playlists.iter().enumerate() {
                        let mut chosen = snap.settings.auto_download_playlists.iter().any(|x| x == &pl.id);
                        if setting_switch_row(ui, ("auto_pl", pi, &pl.id), &pl.name, &format!("{} songs", pl.track_ids.len()), &mut chosen, pal) {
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
                        }
                    }
                }

                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    if pill_btn(ui, "Open Downloads Folder", false, pal).clicked() {
                        open_folder_in_explorer(&self.player.store.downloads_dir);
                    }
                    if pill_btn(ui, "Clear Cover Art Cache", false, pal).clicked() {
                        self.covers.clear_cache();
                        self.show_toast("Cleared in-memory cover cache.", ui.ctx().input(|i| i.time));
                    }
                    if !snap.downloads.is_empty() && pill_btn(ui, "Clear All Offline Downloads", false, pal).clicked() {
                        self.player.clear_downloads();
                    }
                });
            }
            SettingsSection::Backup => {
                ui.label(RichText::new("Permanent Library Protection").size(15.0).strong().color(pal.text_primary));
                ui.label(
                    RichText::new(format!(
                        "{} songs • {} downloads • Auto-saved locally",
                        snap.tracks.len(),
                        snap.downloads.len()
                    ))
                    .size(12.5)
                    .color(pal.text_secondary),
                );
                ui.add_space(12.0);
                if settings_tool_card(ui, "set_sync_row", Icon::Smartphone, "Device Sync (FRFSYNC1)", "Share or merge playlists, likes & listening stats across devices", None, pal).clicked() {
                    self.open_device_sync_modal();
                }
                ui.add_space(8.0);
                if settings_tool_card(ui, "set_export_bk", Icon::Download, "Export Library Backup", "Save all playlists, songs & settings to a JSON file", None, pal).clicked() {
                    let p = self.player.clone();
                    let st = self.backup_status.clone();
                    std::thread::spawn(move || {
                        if let Some(path) = run_win_save_json_dialog() {
                            let msg = match p.export_backup_json() {
                                Ok(json) => match std::fs::write(&path, json) {
                                    Ok(_) => format!("Backup saved to {}", path.display()),
                                    Err(e) => format!("Save failed: {e}"),
                                },
                                Err(e) => e,
                            };
                            *st.lock().unwrap() = Some(msg);
                            p.repaint();
                        }
                    });
                }
                ui.add_space(8.0);
                if settings_tool_card(ui, "set_import_bk", Icon::Upload, "Import / Restore Backup", "Restore all your songs & playlists from a backup file", None, pal).clicked() {
                    let p = self.player.clone();
                    let st = self.backup_status.clone();
                    std::thread::spawn(move || {
                        if let Some(path) = run_win_open_json_dialog() {
                            let msg = match std::fs::read_to_string(&path) {
                                Ok(raw) => match p.import_backup_json(&raw) {
                                    Ok(n) => format!("Imported {n} library/playlist entries."),
                                    Err(e) => e,
                                },
                                Err(e) => format!("Read failed: {e}"),
                            };
                            *st.lock().unwrap() = Some(msg);
                            p.repaint();
                        }
                    });
                }
                if let Some(ref msg) = *self.backup_status.lock().unwrap() {
                    ui.add_space(10.0);
                    ui.label(RichText::new(msg).color(pal.highlight));
                }
                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    if pill_btn(ui, "Open App Data Folder", false, pal).clicked() {
                        open_folder_in_explorer(&self.player.store.data_dir);
                    }
                    if pill_btn(ui, "Reset Settings to Defaults", false, pal).clicked() {
                        self.player.reset_settings_to_defaults();
                        self.show_toast("Settings reset to defaults (library preserved).", ui.ctx().input(|i| i.time));
                    }
                });
                ui.add_space(14.0);
                let (clr_r, clr_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
                ui.painter().rect_filled(clr_r, CornerRadius::same(14), if clr_resp.hovered() { Color32::from_rgba_unmultiplied(180, 45, 70, 50) } else { pal.card });
                ui.painter().rect_stroke(clr_r, CornerRadius::same(14), Stroke::new(1.0_f32, Color32::from_rgb(180, 45, 70)), egui::StrokeKind::Inside);
                icons::paint(ui.painter(), Icon::Trash, Pos2::new(clr_r.center().x - 62.0, clr_r.center().y), 15.0, Color32::from_rgb(251, 113, 133));
                ui.painter().text(Pos2::new(clr_r.center().x + 8.0, clr_r.center().y), egui::Align2::CENTER_CENTER, "Clear all data", egui::FontId::proportional(14.0), Color32::from_rgb(251, 113, 133));
                if clr_resp.clicked() {
                    self.extra.clear_confirm_open = true;
                }
            }
            SettingsSection::Misc => {
                ui.label(RichText::new("WINDOWS DESKTOP INTEGRATION").size(12.0).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                let mut close_tray = self.player.close_to_tray();
                if setting_switch_row(
                    ui,
                    "sw_close_tray",
                    i18n::tr(lang, "Close to System Tray"),
                    "Keep FRF Music running in the system tray when closing the window",
                    &mut close_tray,
                    pal,
                ) {
                    self.player.set_close_to_tray(close_tray);
                }
                let mut discord_rpc = self.player.discord_rpc_enabled();
                if setting_switch_row(
                    ui,
                    "sw_discord_rpc",
                    i18n::tr(lang, "Discord Rich Presence"),
                    "Share your currently playing song on Discord via local IPC",
                    &mut discord_rpc,
                    pal,
                ) {
                    self.player.set_discord_rpc_enabled(discord_rpc);
                }
                let mut smtc = self.player.smtc_enabled();
                if setting_switch_row(
                    ui,
                    "sw_smtc",
                    i18n::tr(lang, "Windows Media Controls (SMTC)"),
                    "Show song artwork and playback controls in Windows taskbar & lock screen",
                    &mut smtc,
                    pal,
                ) {
                    self.player.set_smtc_enabled(smtc);
                }

                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("KEYBOARD SHORTCUTS").size(12.0).strong().color(pal.text_secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill_btn(ui, "Quick Cheat Sheet (?)", false, pal).clicked() {
                            self.shortcuts_modal_open = true;
                        }
                    });
                });
                ui.add_space(6.0);
                for (key, desc) in [
                    ("SPACE / K", "Play / Pause"),
                    ("← / → / J", "Seek -5s / +5s / -10s"),
                    ("↑ / ↓", "Volume up / down 5%"),
                    ("SHIFT+N / P", "Next / Previous track"),
                    ("SHIFT+L", "Like / Unlike current song"),
                    ("B", "Drop timestamp bookmark on current song"),
                    ("S / R", "Toggle Shuffle / Repeat"),
                    ("M / E", "Mute / Toggle Equalizer"),
                    ("L / Q", "Toggle Synced Lyrics / Queue"),
                    ("CTRL+K", "Quick Command Palette (songs, playlists, actions)"),
                    ("CTRL+F / /", "Jump to Search"),
                    ("?", "Toggle Keyboard Shortcuts Cheat Sheet"),
                    ("ALT+← / BACK", "Navigate back (or Mouse Back)"),
                    ("F / H / ESC", "Fullscreen / Hide Controls / Close"),
                    ("MEDIA KEYS", "Global Play/Pause, Next, Previous"),
                ] {
                    let rw = ui.available_width().max(260.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 42.0), Sense::hover());
                    ui.painter().text(Pos2::new(r.left() + 6.0, r.center().y), egui::Align2::LEFT_CENTER, desc, egui::FontId::proportional(14.0), pal.text_primary);
                    let kw = (key.chars().count() as f32 * 7.2 + 18.0).max(46.0);
                    let kr = Rect::from_min_max(Pos2::new(r.right() - kw - 6.0, r.center().y - 12.0), Pos2::new(r.right() - 6.0, r.center().y + 12.0));
                    ui.painter().rect_filled(kr, CornerRadius::same(7), pal.card);
                    ui.painter().rect_stroke(kr, CornerRadius::same(7), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                    ui.painter().text(kr.center(), egui::Align2::CENTER_CENTER, key, egui::FontId::monospace(11.5), pal.text_secondary);
                    ui.painter().line_segment([Pos2::new(r.left() + 4.0, r.bottom()), Pos2::new(r.right() - 4.0, r.bottom())], Stroke::new(1.0_f32, with_alpha(pal.border, 95)));
                }
            }
            SettingsSection::Info => {
                ui.horizontal(|ui| {
                    if let Some(ref tex) = self.logo_tex {
                        let (lr, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        paint_themed_logo(ui, lr, tex, pal);
                        ui.add_space(10.0);
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new("FRF Music").size(18.0).strong().color(pal.text_primary));
                        ui.label(
                            RichText::new(concat!(
                                "Version ",
                                env!("CARGO_PKG_VERSION"),
                                " • Pure-Rust Native Desktop Edition"
                            ))
                            .size(13.0)
                            .color(pal.text_secondary),
                        );
                    });
                });
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Streams are resolved through YouTube Music and public Invidious instances. Downloaded songs are stored on your device for offline playback.")
                        .size(13.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Copyright © 2026 zaxs. Free software under GNU GPL v3.").size(12.5).color(pal.text_secondary));
                    ui.add(egui::Hyperlink::from_label_and_url(
                        "Source code",
                        "https://github.com/zaxdroo/FRF-Music",
                    ));
                });
                ui.add_space(14.0);
                if settings_tool_card(ui, "set_info_lic", Icon::Scale, "Open-source licenses", "Credits for the code and libraries in this app", None, pal).clicked() {
                    self.open_licenses_modal();
                }
                ui.add_space(8.0);
                if settings_tool_card(ui, "set_info_wel", Icon::Info, "Welcome guide", "Pick your artists and language again", None, pal).clicked() {
                    self.extra.welcome_open = true;
                }
                ui.add_space(8.0);
                if settings_tool_card(ui, "set_info_hlth", Icon::Activity, "Playback health", "Check YouTube Music & Invidious connection", None, pal).clicked() {
                    self.health_modal_open = true;
                }
            }
        }
    }

    fn draw_listening_stats_body(&mut self, ui: &mut Ui, pal: &ThemePalette) {
        let stats = self.player.listening_stats();
        ui.horizontal_wrapped(|ui| {
            for (lbl, val) in [
                ("Today", format_duration_words(stats.today_secs)),
                ("This Week", format_duration_words(stats.week_secs)),
                ("Last 30d", format_duration_words(stats.month_secs)),
                ("All Time", format_duration_words(stats.total_secs)),
            ] {
                egui::Frame::NONE.fill(pal.card).corner_radius(CornerRadius::same(14)).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(114.0);
                    ui.label(RichText::new(lbl).size(12.0).color(pal.text_secondary));
                    ui.label(RichText::new(val).strong().size(18.0).color(pal.text_primary));
                });
            }
        });
        ui.add_space(12.0);
        egui::Frame::NONE.fill(pal.card).corner_radius(CornerRadius::same(14)).inner_margin(12.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Current Streak: {} day(s)", stats.streak_days))
                        .strong()
                        .size(14.5)
                        .color(pal.highlight),
                );
                ui.add_space(20.0);
                ui.label(
                    RichText::new(format!("Longest Streak: {} day(s)", stats.longest_streak))
                        .size(13.0)
                        .color(pal.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if pill_btn(ui, "Copy Summary", false, pal)
                        .on_hover_text("Copy shareable listening stats summary")
                        .clicked()
                    {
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
                                "Streak: {} day(s) (Best: {} day(s))",
                                stats.streak_days, stats.longest_streak
                            ),
                        ];
                        if !stats.top_artists.is_empty() {
                            lines.push("\nTop Artists:".into());
                            for (i, (a, s)) in stats.top_artists.iter().take(5).enumerate() {
                                lines.push(format!("{}. {} ({})", i + 1, a, format_duration_words(*s)));
                            }
                        }
                        if !stats.top_songs.is_empty() {
                            lines.push("\nTop Songs:".into());
                            for (i, (t, c)) in stats.top_songs.iter().take(5).enumerate() {
                                lines.push(format!("{}. {} — {} ({c}×)", i + 1, t.title, t.artist));
                            }
                        }
                        ui.ctx().copy_text(lines.join("\n"));
                        self.show_toast("Copied listening stats summary!", ui.ctx().input(|i| i.time));
                    }
                });
            });
        });
        ui.add_space(14.0);
        ui.label(RichText::new("LAST 14 DAYS").size(12.0).strong().color(pal.text_secondary));
        ui.add_space(6.0);
        let max_s = stats.last14.iter().map(|(_, _, s)| *s).max().unwrap_or(1).max(1);
        let chart_w = ui.available_width().clamp(280.0, 580.0);
        let (cr, _) = ui.allocate_exact_size(Vec2::new(chart_w, 122.0), Sense::hover());
        ui.painter().rect_filled(cr, CornerRadius::same(14), pal.card);
        let bw = (chart_w - 28.0) / 14.0;
        for (i, (day_k, lbl, secs)) in stats.last14.iter().enumerate() {
            let frac = (*secs as f32 / max_s as f32).max(0.04);
            let h = (frac * 78.0).max(3.0);
            let x = cr.left() + 14.0 + i as f32 * bw;
            let bar_r = Rect::from_min_max(Pos2::new(x + 3.0, cr.bottom() - 24.0 - h), Pos2::new(x + bw - 3.0, cr.bottom() - 24.0));
            ui.painter().rect_filled(bar_r, CornerRadius::same(3), if *secs > 0 { pal.highlight } else { with_alpha(pal.border, 120) });
            ui.painter().text(Pos2::new(bar_r.center().x, cr.bottom() - 12.0), egui::Align2::CENTER_CENTER, lbl, egui::FontId::proportional(10.0), pal.text_secondary);
            let col_r = Rect::from_min_max(Pos2::new(x, cr.top()), Pos2::new(x + bw, cr.bottom()));
            ui.interact(col_r, Id::new(("stat_day", i)), Sense::hover())
                .on_hover_text(format!("{day_k}: {}", format_duration_words(*secs)));
        }
        if !stats.top_artists.is_empty() {
            ui.add_space(16.0);
            ui.label(RichText::new("TOP ARTISTS").size(12.0).strong().color(pal.text_secondary));
            ui.add_space(6.0);
            let max_a = stats.top_artists.first().map(|(_, s)| *s).unwrap_or(1).max(1) as f32;
            for (i, (name, secs)) in stats.top_artists.iter().enumerate() {
                egui::Frame::NONE
                    .fill(pal.card)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("#{}", i + 1)).strong().color(pal.text_secondary));
                            ui.label(RichText::new(name).strong().size(13.5));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(format_duration_words(*secs)).size(12.0).color(pal.highlight));
                            });
                        });
                        let frac = (*secs as f32 / max_a).clamp(0.03, 1.0);
                        let (pr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(100.0), 5.0), Sense::hover());
                        ui.painter().rect_filled(pr, CornerRadius::same(3), pal.surface);
                        ui.painter().rect_filled(
                            Rect::from_min_size(pr.left_top(), Vec2::new(pr.width() * frac, pr.height())),
                            CornerRadius::same(3),
                            pal.highlight,
                        );
                    });
                ui.add_space(4.0);
            }
        }
        if !stats.top_songs.is_empty() {
            ui.add_space(16.0);
            ui.label(RichText::new("TOP SONGS").size(12.0).strong().color(pal.text_secondary));
            ui.add_space(6.0);
            let songs_only: Vec<Track> = stats.top_songs.iter().map(|(t, _)| t.clone()).collect();
            for (i, (t, cnt)) in stats.top_songs.iter().enumerate() {
                let tex = t.cover_url.as_deref().and_then(|u| self.covers.get(ui.ctx(), u)).map(|(h, _)| h);
                egui::Frame::NONE
                    .fill(pal.card)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let resp = ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("#{}", i + 1)).strong().size(12.5).color(pal.text_secondary));
                            let (ar, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                            paint_rounded_cover(ui.painter(), ar, 6.0, tex.as_ref(), pal.surface, pal.text_secondary);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&t.title).strong().size(13.0));
                                ui.label(RichText::new(&t.artist).size(11.5).color(pal.text_secondary));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(format!("{cnt}×")).strong().size(12.5).color(pal.highlight));
                            });
                        }).response.interact(Sense::click());
                        if resp.clicked() {
                            self.player.play_queue(songs_only.clone(), i);
                        }
                    });
                ui.add_space(4.0);
            }
        }
    }

    fn draw_playback_health_body(&mut self, ui: &mut Ui, snap: &UiSnapshot, pal: &ThemePalette) {
        let now = ui.ctx().input(|i| i.time);
        if self.cached_ram_mb.1.is_none() || now - self.cached_ram_mb.0 >= 2.0 {
            self.cached_ram_mb = (now, crate::win_integration::process_memory_usage_mb());
        }
        if self.cached_audio_devices.1.is_empty() || now - self.cached_audio_devices.0 >= 3.0 {
            let (cur, all) = self.player.output_device_info();
            self.cached_audio_devices = (now, cur, all);
        }
        let dev_name = if self.cached_audio_devices.1.is_empty() {
            "Default Output".to_string()
        } else {
            self.cached_audio_devices.1.clone()
        };
        let out_rate = self.player.output_sample_rate();
        let out_rate_str = crate::audio::AudioStreamInfo::sample_rate_label(out_rate);
        let stream_info = self.player.current_stream_info();
        let stream_src = self.player.current_stream_source();
        let active_stream_str = match (stream_info.as_ref(), stream_src.as_deref()) {
            (Some(info), Some(src)) => {
                let d = info.detail_line();
                if d.is_empty() { src.to_string() } else { format!("{d} ({src})") }
            }
            (Some(info), None) => info.detail_line(),
            (None, Some(src)) => src.to_string(),
            (None, None) => "Idle".to_string(),
        };
        let ram_str = match self.cached_ram_mb.1 {
            Some((ws, priv_)) => format!("{ws:.1} MB RAM ({priv_:.1} MB private)"),
            None => "Unavailable".to_string(),
        };
        let offline_str = format!(
            "{} tracks · {}",
            snap.downloads.len(),
            format_file_size(snap.offline_bytes)
        );

        egui::Frame::NONE
            .fill(pal.card)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("LIVE SYSTEM TELEMETRY").size(11.0).strong().color(pal.text_secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if micro_chip(ui, "Trim RAM", false, pal)
                            .on_hover_text("Ask Windows to reclaim idle working-set pages")
                            .clicked()
                        {
                            crate::win_integration::trim_process_working_set();
                            self.cached_ram_mb = (now, crate::win_integration::process_memory_usage_mb());
                        }
                    });
                });
                ui.add_space(4.0);
                for (k, v, hi) in [
                    ("Memory", ram_str.as_str(), true),
                    (
                        "Audio Output",
                        &if out_rate_str.is_empty() {
                            dev_name.clone()
                        } else {
                            format!("{dev_name} · {out_rate_str}")
                        },
                        false,
                    ),
                    ("Active Stream", active_stream_str.as_str(), stream_info.is_some()),
                    ("Offline Cache", offline_str.as_str(), false),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{k}:")).size(12.0).strong().color(pal.text_secondary));
                        ui.add(
                            egui::Label::new(
                                RichText::new(v)
                                    .size(12.0)
                                    .color(if hi { pal.highlight } else { pal.text_primary }),
                            )
                            .truncate(),
                        );
                    });
                }
            });
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("STREAM RESOLUTION LOG").size(12.0).strong().color(pal.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pill_btn(ui, "Test Playback", true, pal).clicked() {
                    *self.extra.health_test_result.lock().unwrap() = Some("Testing stream resolution...".into());
                    self.player.test_playback_health(self.extra.health_test_result.clone());
                }
                if pill_btn(ui, "Copy Report", false, pal).clicked() {
                    let mut lines = vec![
                        "FRF Music Native Diagnostic Report".to_string(),
                        format!("Memory: {ram_str}"),
                        format!(
                            "Output: {}{}",
                            dev_name,
                            if out_rate_str.is_empty() { String::new() } else { format!(" · {out_rate_str}") }
                        ),
                        format!("Active Stream: {active_stream_str}"),
                        format!("Offline Cache: {offline_str}"),
                        String::new(),
                    ];
                    for ev in snap.health_events.iter().rev().take(30) {
                        lines.push(format!(
                            "{} | {} | {} ms | {}",
                            if ev.ok { "OK" } else { "FAIL" },
                            ev.source,
                            ev.ms,
                            ev.error.as_deref().unwrap_or("")
                        ));
                    }
                    ui.ctx().copy_text(lines.join("\n"));
                    self.extra.health_copied_until = ui.ctx().input(|i| i.time) + 2.5;
                }
                if !snap.health_events.is_empty() && pill_btn(ui, "Clear Log", false, pal).clicked() {
                    self.player.clear_health_log();
                }
            });
        });
        if let Some(ref res) = *self.extra.health_test_result.lock().unwrap() {
            ui.add_space(6.0);
            ui.label(RichText::new(res).size(12.5).color(pal.highlight));
        }
        if ui.ctx().input(|i| i.time) < self.extra.health_copied_until {
            ui.label(RichText::new("Copied diagnostic report to clipboard.").size(12.0).color(pal.highlight));
        }
        ui.add_space(8.0);
        if snap.health_events.is_empty() {
            ui.label(RichText::new("No stream events recorded yet. Click 'Test Playback' to check connectivity.").size(12.5).color(pal.text_secondary));
        }
        for ev in snap.health_events.iter().rev().take(30) {
            let status = if ev.ok { "OK" } else { "FAIL" };
            let col = if ev.ok { Color32::from_rgb(52, 211, 153) } else { Color32::from_rgb(251, 113, 133) };
            ui.horizontal(|ui| {
                ui.label(RichText::new(status).strong().size(12.0).color(col));
                ui.label(RichText::new(&ev.source).strong().size(12.5));
                ui.label(RichText::new(format!("{} ms", ev.ms)).size(12.0).color(pal.text_secondary));
                if let Some(ref err) = ev.error {
                    ui.label(RichText::new(err).size(12.0).color(pal.text_secondary));
                }
            });
        }
    }

    fn draw_shortcuts_modal_body(&self, ui: &mut Ui, pal: &ThemePalette) {
        let sections: &[(&str, &[(&str, &str)])] = &[
            (
                "PLAYBACK",
                &[
                    ("Space / K", "Play or pause"),
                    ("← / →", "Seek backward / forward 5 seconds"),
                    ("J", "Seek backward 10 seconds"),
                    ("Shift+N / Ctrl+→", "Next track"),
                    ("Shift+P / Ctrl+←", "Previous track (or restart if > 3s)"),
                    ("↑ / ↓", "Volume up / down 5% (or scroll over volume bar)"),
                    ("M", "Mute / unmute"),
                    ("S / R", "Toggle Shuffle / cycle Repeat mode"),
                    ("Media Keys", "Global Play/Pause, Next, Previous"),
                ],
            ),
            (
                "NAVIGATION & VIEWS",
                &[
                    ("Ctrl+K", "Open Command Palette (jump to songs, playlists, actions)"),
                    ("Ctrl+F / /", "Jump to Search"),
                    ("F", "Toggle Fullscreen Player"),
                    ("L / Q", "Toggle Lyrics / Queue panel"),
                    ("E", "Toggle Equalizer & Audio Profiles"),
                    ("H", "Hide/show buttons in Fullscreen Lyrics"),
                    ("Alt+← / Backspace", "Navigate back (also Mouse Back button)"),
                    ("? / Esc", "Toggle this sheet / close active dialog"),
                ],
            ),
            (
                "TRACKS & MOUSE TIPS",
                &[
                    ("Shift+L", "Like or unlike current song"),
                    ("B", "Drop timestamp bookmark at current position"),
                    ("Double-click art", "Quick-like current track"),
                    ("Hover seekbar", "Preview exact timestamp & bookmark label"),
                    ("Drag rows", "Reorder tracks in Up Next queue & custom playlists"),
                    ("Right-click", "Track context menu, or right-click lyric line for Lyric Card"),
                ],
            ),
        ];

        for (si, (heading, rows)) in sections.iter().enumerate() {
            if si > 0 {
                ui.add_space(10.0);
            }
            ui.label(RichText::new(*heading).size(11.5).strong().color(pal.highlight));
            ui.add_space(4.0);
            for &(key, desc) in *rows {
                let rw = ui.available_width().max(260.0);
                let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 32.0), Sense::hover());
                ui.painter().text(
                    Pos2::new(r.left() + 4.0, r.center().y),
                    egui::Align2::LEFT_CENTER,
                    desc,
                    egui::FontId::proportional(13.0),
                    pal.text_primary,
                );
                let kw = (key.chars().count() as f32 * 6.8 + 16.0).max(40.0);
                let kr = Rect::from_min_max(
                    Pos2::new(r.right() - kw - 4.0, r.center().y - 10.5),
                    Pos2::new(r.right() - 4.0, r.center().y + 10.5),
                );
                ui.painter().rect_filled(kr, CornerRadius::same(6), pal.card);
                ui.painter().rect_stroke(
                    kr,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, pal.border),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    kr.center(),
                    egui::Align2::CENTER_CENTER,
                    key,
                    egui::FontId::monospace(10.5),
                    pal.text_secondary,
                );
                ui.painter().line_segment(
                    [Pos2::new(r.left() + 2.0, r.bottom()), Pos2::new(r.right() - 2.0, r.bottom())],
                    Stroke::new(1.0_f32, with_alpha(pal.border, 70)),
                );
            }
        }
    }

    fn draw_equalizer_body(&mut self, ui: &mut Ui, snap: &UiSnapshot, pal: &ThemePalette) {
        let lang = snap.settings.language.as_str();
        let mut eq = snap.settings.equalizer.clone();
        if eq.bands.len() < 5 {
            eq.bands.resize(5, 0.0);
        }
        let mut changed = false;

        let now = ui.ctx().input(|i| i.time);
        if self.cached_audio_devices.1.is_empty() || now - self.cached_audio_devices.0 >= 3.0 {
            let (cur, all) = self.player.output_device_info();
            self.cached_audio_devices = (now, cur, all);
        }
        let cur_dev = self.cached_audio_devices.1.clone();
        let all_devs = self.cached_audio_devices.2.clone();
        let all_devs_count = all_devs.len();
        let has_saved_profile = self.player.device_audio_profile(&cur_dev).is_some();

        egui::Frame::NONE
            .fill(pal.card)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{}:", i18n::tr(lang, "Audio Output")))
                            .strong()
                            .size(12.5)
                            .color(pal.text_secondary),
                    );
                    ui.label(RichText::new(&cur_dev).strong().size(12.5).color(pal.highlight));
                    ui.label(
                        RichText::new(format!("({all_devs_count} detected)"))
                            .size(11.5)
                            .color(pal.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_btn(ui, "eq_dev_refresh", Icon::Refresh, 26.0, 14.0, pal.text_secondary, pal.surface)
                            .on_hover_text("Refresh output devices")
                            .clicked()
                        {
                            self.cached_audio_devices.0 = -100.0;
                        }
                    });
                });
                if all_devs.len() > 1 {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        for dev in &all_devs {
                            let is_active = dev == &cur_dev;
                            if pill_btn(ui, dev, is_active, pal).clicked() && !is_active {
                                self.player.set_audio_device(dev);
                                self.cached_audio_devices.1 = dev.clone();
                                self.show_toast(format!("Switched audio profile to {dev}"), now);
                            }
                        }
                    });
                }
                let mut per_dev = self.player.per_device_profiles_enabled();
                if setting_switch_row(
                    ui,
                    "sw_eq_per_dev",
                    i18n::tr(lang, "Per-Device Audio Profiles"),
                    "Auto-save & restore volume, EQ, balance, mono & pitch per output device",
                    &mut per_dev,
                    pal,
                ) {
                    self.player.set_per_device_profiles_enabled(per_dev);
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if pill_btn(ui, i18n::tr(lang, "Save Profile for Current Device"), false, pal)
                        .on_hover_text("Save current EQ, volume, stereo balance, mono & pitch for this output device")
                        .clicked()
                    {
                        self.player.save_current_device_profile();
                        self.show_toast(format!("Saved audio profile for '{cur_dev}'"), now);
                    }
                    if has_saved_profile {
                        ui.label(
                            RichText::new(format!("✓ {}", i18n::tr(lang, "Device Audio Profile")))
                                .size(11.5)
                                .strong()
                                .color(pal.highlight),
                        );
                    }
                });
            });
        ui.add_space(10.0);

        if setting_switch_row(ui, "sw_eq_enabled", "Enable Equalizer", "Apply 5-band parametric EQ & surround processing", &mut eq.enabled, pal) {
            changed = true;
        }
        let mut norm_vol = snap.settings.normalize_volume.unwrap_or(false);
        if setting_switch_row(
            ui,
            "sw_eq_norm_vol",
            "Volume normalization",
            "Turns loud songs down so they play at a similar level",
            &mut norm_vol,
            pal,
        ) {
            self.player.update_settings_with(|s| s.normalize_volume = Some(norm_vol));
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("PRESETS").size(11.5).strong().color(pal.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pill_btn(ui, "Reset Flat", false, pal)
                    .on_hover_text("Reset all bands, bass boost, and surround to 0")
                    .clicked()
                {
                    eq.preset = "flat".into();
                    eq.bands = vec![0.0; 5];
                    eq.bass_boost = 0.0;
                    eq.surround = 0.0;
                    changed = true;
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for p in EQ_PRESETS {
                if pill_btn(ui, p.name, eq.preset == p.id, pal).clicked() {
                    eq.preset = p.id.into();
                    eq.bands = p.bands.to_vec();
                    eq.bass_boost = p.bass;
                    eq.surround = p.surround;
                    eq.enabled = true;
                    changed = true;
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
                    }
                    if icon_btn(ui, ("del_eq", &cp.name), Icon::Close, 22.0, 11.0, pal.text_secondary, pal.card)
                        .on_hover_text("Delete custom preset")
                        .clicked()
                    {
                        self.player.delete_custom_eq_preset(&cp.name);
                    }
                });
            }
        });
        ui.add_space(12.0);

        // Smooth Interactive Frequency Response Curve Graph (purple -> pink -> blue gradient matching EqualizerModal.tsx)
        let graph_w = ui.available_width().clamp(260.0, 740.0);
        let (gr, gr_resp) = ui.allocate_exact_size(Vec2::new(graph_w, 122.0), Sense::click_and_drag());
        ui.painter().rect_filled(gr, CornerRadius::same(14), pal.surface);
        ui.painter().rect_stroke(gr, CornerRadius::same(14), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Middle);
        let pad_x = 20.0_f32;
        let pad_y = 16.0_f32;
        let inner = gr.shrink2(Vec2::new(pad_x, pad_y));
        let mid_y = inner.center().y;
        let knot_xs = [0.08_f32, 0.28, 0.50, 0.72, 0.92];
        let eq_freq_labels = ["60Hz", "230Hz", "910Hz", "3.6kHz", "14kHz"];

        // Interactive drag/click directly on the graph to adjust nearest band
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
                    changed = true;
                }
            }
        }

        for (frac, lbl) in [(0.0_f32, "+12"), (0.5, "0"), (1.0, "-12")] {
            let y = inner.top() + inner.height() * frac;
            let stroke_col = if (frac - 0.5).abs() < 0.01 { with_alpha(pal.text_secondary, 95) } else { with_alpha(pal.border, 115) };
            ui.painter().line_segment([Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)], Stroke::new(1.0_f32, stroke_col));
            ui.painter().text(
                Pos2::new(gr.left() + 4.0, y),
                egui::Align2::LEFT_CENTER,
                lbl,
                egui::FontId::monospace(9.0),
                with_alpha(pal.text_secondary, 130),
            );
        }

        let knot_db: Vec<f32> = if eq.enabled {
            (0..5)
                .map(|i| {
                    let lift = if i == 0 { eq.bass_boost * 0.45 } else if i == 1 { eq.bass_boost * 0.2 } else { 0.0 };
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
            let clamped = x_norm.clamp(0.0, 1.0);
            if clamped <= knot_xs[0] {
                return knot_db[0];
            }
            if clamped >= knot_xs[4] {
                return knot_db[4];
            }
            for seg in 0..4 {
                if clamped >= knot_xs[seg] && clamped <= knot_xs[seg + 1] {
                    let t = (clamped - knot_xs[seg]) / (knot_xs[seg + 1] - knot_xs[seg]);
                    let p0 = knot_db[seg.saturating_sub(1)];
                    let p1 = knot_db[seg];
                    let p2 = knot_db[seg + 1];
                    let p3 = knot_db[(seg + 2).min(4)];
                    return catmull(p0, p1, p2, p3, t).clamp(-12.0, 12.0);
                }
            }
            0.0
        };
        let grad_color = |t: f32| -> Color32 {
            if !eq.enabled {
                return pal.text_secondary;
            }
            let c_purple = Color32::from_rgb(168, 85, 247); // #a855f7
            let c_pink = Color32::from_rgb(236, 72, 153);   // #ec4899
            let c_blue = Color32::from_rgb(59, 130, 246);   // #3b82f6
            if t < 0.5 {
                blend(c_purple, c_pink, t * 2.0)
            } else {
                blend(c_pink, c_blue, (t - 0.5) * 2.0)
            }
        };

        let samples = 60usize;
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
            let seg_col = grad_color(mid_t);
            ui.painter().line_segment([w[0].1, w[1].1], Stroke::new(5.0_f32, with_alpha(seg_col, 50)));
            ui.painter().line_segment([w[0].1, w[1].1], Stroke::new(2.4_f32, seg_col));
        }
        let hover_pos = gr_resp.hover_pos();
        for (i, &nx) in knot_xs.iter().enumerate() {
            let px = inner.left() + inner.width() * nx;
            let py = mid_y - (knot_db[i] / 12.0) * (inner.height() * 0.44);
            let pt = Pos2::new(px, py);
            let kc = grad_color(nx);
            let near = hover_pos.is_some_and(|hp| (hp.x - px).abs() < inner.width() * 0.1);
            if near {
                ui.painter().circle_filled(pt, 9.5, with_alpha(kc, 64));
            }
            ui.painter().circle_filled(pt, if near { 5.8 } else { 4.6 }, Color32::WHITE);
            ui.painter().circle_stroke(pt, if near { 5.8 } else { 4.6 }, Stroke::new(2.2_f32, kc));
            ui.painter().text(
                Pos2::new(px, gr.bottom() - 7.0),
                egui::Align2::CENTER_CENTER,
                eq_freq_labels[i],
                egui::FontId::proportional(9.5),
                with_alpha(pal.text_secondary, if near { 240 } else { 150 }),
            );
        }
        gr_resp.on_hover_text("Click or drag on the graph to shape EQ bands");
        ui.add_space(14.0);

        let labels = ["60Hz", "230Hz", "910Hz", "3.6kHz", "14kHz"];
        egui::Frame::NONE
            .fill(pal.surface)
            .corner_radius(CornerRadius::same(16))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .inner_margin(20.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, lbl) in labels.iter().enumerate() {
                        ui.vertical(|ui| {
                            ui.set_width(72.0);
                            ui.label(RichText::new(format!("{:+.0} dB", eq.bands[i])).monospace().size(12.0).color(pal.highlight));
                            let mut val = eq.bands[i];
                            if ui.add(egui::Slider::new(&mut val, -12.0..=12.0).vertical().show_value(false)).changed() {
                                eq.bands[i] = val;
                                eq.preset = "custom".into();
                                changed = true;
                            }
                            ui.label(RichText::new(*lbl).strong().size(12.0));
                        });
                    }
                });
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Bass Boost").strong());
                    if ui.add(egui::Slider::new(&mut eq.bass_boost, 0.0..=10.0).step_by(0.5)).changed() {
                        eq.preset = "custom".into();
                        changed = true;
                    }
                    ui.add_space(16.0);
                    ui.label(RichText::new("Surround").strong());
                    if ui.add(egui::Slider::new(&mut eq.surround, 0.0..=10.0).step_by(0.5)).changed() {
                        eq.preset = "custom".into();
                        changed = true;
                    }
                });
                ui.add_space(14.0);
                ui.separator();
                ui.add_space(10.0);

                // Stereo Balance (-1.0 L <-> 0.0 C <-> +1.0 R), Mono Audio & Preserve Vocal Pitch
                let mut bal = self.player.stereo_balance();
                let bal_lbl = if bal.abs() < 0.02 {
                    "Center".to_string()
                } else if bal < 0.0 {
                    format!("L {:.0}%", (-bal) * 100.0)
                } else {
                    format!("R {:.0}%", bal * 100.0)
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(i18n::tr(lang, "Stereo Balance")).strong());
                    ui.add_space(6.0);
                    ui.label(RichText::new("L").strong().size(11.5).color(pal.text_secondary));
                    let bal_resp = ui
                        .add(
                            egui::Slider::new(&mut bal, -1.0..=1.0)
                                .step_by(0.05)
                                .show_value(false),
                        )
                        .on_hover_text("Double-click to recenter");
                    ui.label(RichText::new("R").strong().size(11.5).color(pal.text_secondary));
                    ui.label(RichText::new(&bal_lbl).monospace().size(11.5).color(pal.highlight));
                    if bal_resp.double_clicked() {
                        self.player.set_stereo_balance(0.0);
                    } else if bal_resp.changed() {
                        let snapped = if bal.abs() < 0.03 { 0.0 } else { bal };
                        self.player.set_stereo_balance(snapped);
                    }
                    if bal.abs() >= 0.02 && pill_btn(ui, "Center", false, pal).clicked() {
                        self.player.set_stereo_balance(0.0);
                    }
                });
                ui.add_space(4.0);
                let mut mono_on = self.player.mono_audio();
                if setting_switch_row(
                    ui,
                    "sw_eq_mono",
                    i18n::tr(lang, "Mono Audio"),
                    "Combine stereo channels into balanced mono output",
                    &mut mono_on,
                    pal,
                ) {
                    self.player.set_mono_audio(mono_on);
                }
                let mut pitch_on = self.player.preserve_pitch();
                if setting_switch_row(
                    ui,
                    "sw_eq_pitch",
                    i18n::tr(lang, "Preserve Vocal Pitch"),
                    "Time-stretch playback speed without shifting vocal pitch",
                    &mut pitch_on,
                    pal,
                ) {
                    self.player.set_preserve_pitch(pitch_on);
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.eq_custom_name)
                            .hint_text("Save current curve as preset...")
                            .desired_width(210.0),
                    );
                    if pill_btn(ui, "Save Preset", !self.eq_custom_name.trim().is_empty(), pal).clicked() {
                        let clean = self.eq_custom_name.trim().to_string();
                        if !clean.is_empty() {
                            self.player.save_custom_eq_preset(&clean, &eq);
                            eq.preset = format!("custom:{clean}");
                            self.eq_custom_name.clear();
                            changed = true;
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if pill_btn(ui, i18n::tr(lang, "Export Presets"), false, pal)
                        .on_hover_text("Copy custom EQ presets JSON to clipboard & save to file")
                        .clicked()
                    {
                        match self.player.export_custom_eq_presets_json() {
                            Ok(json) => {
                                ui.ctx().copy_text(json.clone());
                                self.show_toast("Copied EQ presets JSON to clipboard — choose a file to save...", now);
                                let p = self.player.clone();
                                let toast_slot = self.pending_async_toast.clone();
                                std::thread::spawn(move || {
                                    if let Some(path) = run_win_save_json_dialog() {
                                        let msg = match std::fs::write(&path, json) {
                                            Ok(_) => format!("Exported EQ presets to {}", path.display()),
                                            Err(e) => format!("EQ export failed: {e}"),
                                        };
                                        *toast_slot.lock().unwrap() = Some(msg);
                                        p.repaint();
                                    }
                                });
                            }
                            Err(e) => self.show_toast(format!("Export failed: {e}"), now),
                        }
                    }
                    if pill_btn(ui, i18n::tr(lang, "Import Presets"), false, pal)
                        .on_hover_text("Import custom EQ presets from a JSON file")
                        .clicked()
                    {
                        let p = self.player.clone();
                        let toast_slot = self.pending_async_toast.clone();
                        std::thread::spawn(move || {
                            if let Some(path) = run_win_open_json_dialog() {
                                let msg = match std::fs::read_to_string(&path) {
                                    Ok(raw) => match p.import_custom_eq_presets_json(&raw) {
                                        Ok(n) => format!("Imported {n} custom EQ preset(s)."),
                                        Err(e) => format!("EQ import failed: {e}"),
                                    },
                                    Err(e) => format!("Read failed: {e}"),
                                };
                                *toast_slot.lock().unwrap() = Some(msg);
                                p.repaint();
                            }
                        });
                    }
                    if pill_btn(ui, "Paste JSON", self.eq_import_paste_open, pal)
                        .on_hover_text("Paste custom EQ preset JSON from clipboard")
                        .clicked()
                    {
                        self.eq_import_paste_open = !self.eq_import_paste_open;
                    }
                });
                if self.eq_import_paste_open {
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.eq_import_paste_buf)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("Paste exported custom EQ preset JSON here..."),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if pill_btn(ui, "Apply Import", !self.eq_import_paste_buf.trim().is_empty(), pal).clicked() {
                            match self.player.import_custom_eq_presets_json(&self.eq_import_paste_buf) {
                                Ok(n) => {
                                    self.show_toast(format!("Imported {n} custom EQ preset(s)."), now);
                                    self.eq_import_paste_buf.clear();
                                    self.eq_import_paste_open = false;
                                }
                                Err(e) => self.show_toast(format!("EQ import failed: {e}"), now),
                            }
                        }
                        if pill_btn(ui, "Cancel", false, pal).clicked() {
                            self.eq_import_paste_buf.clear();
                            self.eq_import_paste_open = false;
                        }
                    });
                }
            });

        if changed {
            self.player.update_eq(EqualizerSettings {
                enabled: eq.enabled,
                preset: eq.preset,
                bands: eq.bands,
                bass_boost: eq.bass_boost,
                surround: eq.surround,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_now_playing_panel(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        cover_tex: Option<&CoverArt>,
        art_pal: Option<ArtPalette>,
        now_s: f32,
    ) {
        if snap.settings.album_art_colors.unwrap_or(true) {
            if let Some(ap) = art_pal {
                // Matches DesktopFrame.tsx:117 linear-gradient(to bottom, artColors.dark 0%, transparent 70%)
                let panel_rect = ui.max_rect().expand2(Vec2::new(18.0, 14.0));
                let grad_rect = Rect::from_min_max(
                    panel_rect.left_top(),
                    Pos2::new(panel_rect.right(), panel_rect.top() + panel_rect.height() * 0.70),
                );
                paint_vertical_gradient(ui.painter(), grad_rect, pal.art_tint(ap.dark, ap.rgb), pal.surface);
            }
        }

        ui.horizontal(|ui| {
            if snap.is_resolving {
                ui.spinner();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "hide_player_panel", Icon::PanelRightClose, 28.0, 15.0, pal.text_secondary, pal.card)
                    .on_hover_text("Hide player panel")
                    .clicked()
                {
                    self.show_right_panel = false;
                }
                if snap.current_track.is_some()
                    && icon_btn(ui, "np_stop_close", Icon::Close, 28.0, 13.5, pal.text_secondary, pal.card)
                        .on_hover_text("Stop & close track")
                        .clicked()
                {
                    self.player.stop_playback();
                }
                if snap.current_track.is_some()
                    && icon_btn(ui, "expand_player_btn", Icon::Maximize, 28.0, 14.0, pal.text_secondary, pal.card)
                        .on_hover_text("Fullscreen player (F)")
                        .clicked()
                {
                    self.expanded_player = true;
                }
                let cast_col = if snap.active_cast_name.is_some() { pal.highlight } else { pal.text_secondary };
                if icon_btn(ui, "np_cast", Icon::Cast, 28.0, 14.0, cast_col, pal.card)
                    .on_hover_text("Play on TV / UPnP speaker")
                    .clicked()
                {
                    self.open_cast_modal();
                }
                if icon_btn(
                    ui,
                    "np_art_style",
                    if self.square_cover_art { Icon::Disc } else { Icon::ImagePlus },
                    28.0,
                    14.0,
                    pal.text_secondary,
                    pal.card,
                )
                .on_hover_text(if self.square_cover_art { "Switch to vinyl view" } else { "Switch to cover art" })
                .clicked()
                {
                    self.square_cover_art = !self.square_cover_art;
                    let next_style = if self.square_cover_art { "rounded" } else { "vinyl" };
                    self.player.update_settings_with(|s| s.now_playing_art_style = next_style.into());
                }
            });
        });

        let Some(ref ct) = snap.current_track else {
            let lang = snap.settings.language.as_str();
            ui.add_space((ui.available_height() * 0.25).max(40.0));
            ui.vertical_centered(|ui| {
                let (box_r, _) = ui.allocate_exact_size(Vec2::splat(156.0), Sense::hover());
                ui.painter().rect_filled(box_r, CornerRadius::same(16), pal.card);
                icons::paint(ui.painter(), Icon::Play, box_r.center(), 36.0, pal.text_secondary);
                ui.add_space(20.0);
                ui.label(RichText::new(i18n::tr(lang, "Nothing playing yet")).size(14.5).color(pal.text_secondary));
                ui.add_space(4.0);
                ui.label(RichText::new("Pick a song and it will show up here").size(12.0).color(pal.text_secondary));
            });
            return;
        };

        if self.last_cover_track_id != ct.id {
            self.last_cover_track_id = ct.id.clone();
            self.cover_pop_at = now_s as f64;
        }
        let cover_anim_scale = if snap.settings.reduced_motion {
            1.0_f32
        } else {
            let elapsed = (now_s as f64 - self.cover_pop_at).max(0.0) as f32;
            let pop_p = (elapsed / 0.18).clamp(0.0, 1.0);
            if pop_p < 1.0 {
                // 30 FPS transition avoids saturating the software rasterizer on track switch.
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
            }
            let pop_e = 1.0 - (1.0 - pop_p).powi(3);
            0.94 + 0.06 * pop_e
        };
        let avail_panel_w = ui.available_width().max(180.0);
        let vinyl_radius = (avail_panel_w * 0.36).clamp(68.0, 108.0);
        let art_box_h = vinyl_radius * 2.24;
        let (disc_rect, disc_resp) = ui.allocate_exact_size(Vec2::new(avail_panel_w, art_box_h), Sense::click());
        let halo_color = art_pal.map(|a| a.accent).unwrap_or(pal.highlight);
        if self.square_cover_art {
            // Constant crisp square geometry during steady playback avoids expensive per-frame
            // CPU resampling and soft-shadow overdraw.
            let side = (vinyl_radius * 1.92 * cover_anim_scale).min(avail_panel_w - 8.0).min(art_box_h - 12.0);
            let sq = Rect::from_center_size(disc_rect.center(), Vec2::splat(side));
            if snap.is_playing {
                ui.painter().rect_filled(
                    sq.expand(4.0),
                    CornerRadius::same(21),
                    with_alpha(halo_color, 34),
                );
            }
            paint_rounded_cover(ui.painter(), sq, 16.0, cover_tex, pal.card, pal.text_secondary);
            ui.painter().rect_stroke(
                sq,
                CornerRadius::same(16),
                Stroke::new(1.0_f32, with_alpha(if snap.is_playing { halo_color } else { pal.border }, 90)),
                egui::StrokeKind::Inside,
            );
        } else {
            paint_spinning_vinyl(
                ui.painter(),
                disc_rect.center(),
                vinyl_radius * cover_anim_scale,
                self.vinyl_angle,
                cover_tex,
                halo_color,
                pal.card,
                pal.primary,
                snap.is_playing,
                now_s * 1.6,
            );
        }
        if (now_s as f64) < self.heart_pop_until {
            let rem = ((self.heart_pop_until - now_s as f64) / 0.85).clamp(0.0, 1.0) as f32;
            let sz = 44.0 + (1.0 - rem) * 26.0;
            icons::paint(ui.painter(), Icon::Heart { filled: true }, disc_rect.center(), sz, with_alpha(pal.highlight, (rem * 245.0) as u8));
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        if disc_resp.on_hover_text("Double-click artwork to like/unlike").double_clicked() {
            let was_fav = snap.favorites.iter().any(|id| id == &ct.id);
            self.player.toggle_favorite(ct);
            if !was_fav {
                self.heart_pop_until = now_s as f64 + 0.85;
            }
            self.show_toast(
                if was_fav { "Removed from Favorites" } else { "Added to Favorites" },
                now_s as f64,
            );
        }

        let vis_mode = snap.settings.visualizer_mode.as_str();
        if !snap.settings.reduced_motion && snap.is_playing {
            let spec = self.player.spectrum_bars();
            if vis_mode == "ring" {
                paint_ring_visualizer(ui.painter(), disc_rect.center(), vinyl_radius, &spec, halo_color);
            } else if vis_mode == "orbit" {
                paint_orbit_visualizer(ui.painter(), disc_rect.center(), vinyl_radius, &spec, halo_color, now_s * 0.9);
            } else if vis_mode == "bars" || vis_mode == "wave" || vis_mode == "mirror" || vis_mode == "pulse" {
                let (vr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
                let wave = self.player.waveform_samples();
                paint_strip_visualizer(ui.painter(), vr, vis_mode, &spec, &wave, halo_color);
            }
        }

        ui.add_space(10.0);
        let is_fav = snap.favorites.iter().any(|id| id == &ct.id);
        // The title gets the whole width and wraps (up to 3 lines); buttons sit below.
        let mut title = egui::text::LayoutJob::simple(
            ct.title.clone(),
            egui::FontId::proportional(17.0),
            pal.text_primary,
            ui.available_width(),
        );
        title.wrap.max_rows = 3;
        ui.add(egui::Label::new(title).wrap());
        ui.horizontal(|ui| {
            let (u_r, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
            icons::paint(ui.painter(), Icon::User, u_r.center(), 12.0, pal.highlight);
            if ui.add(egui::Label::new(RichText::new(&ct.artist).size(13.0).color(pal.text_secondary)).truncate().sense(Sense::click())).clicked() {
                let a = ct.artist.clone();
                self.open_artist(&a, ctx);
            }
        });
        ui.add_space(6.0);
        // Perfectly centered action row (accounts dynamically for 4 vs 5 buttons with zero extra spacing drift).
        let act_btn_sz = 28.0_f32;
        let act_gap = 10.0_f32;
        let act_count = if ct.youtube_id.is_some() { 5.0_f32 } else { 4.0_f32 };
        let act_row_w = act_count * act_btn_sz + (act_count - 1.0) * act_gap;
        let act_lead = ((ui.available_width() - act_row_w) * 0.5).max(0.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(act_lead);
            if icon_btn(ui, "np_fav", Icon::Heart { filled: is_fav }, act_btn_sz, 16.0, if is_fav { pal.highlight } else { pal.text_secondary }, pal.card).on_hover_text("Like").clicked() {
                self.player.toggle_favorite(ct);
            }
            ui.add_space(act_gap);
            if icon_btn(ui, "np_pl", Icon::ListPlus, act_btn_sz, 16.0, pal.text_secondary, pal.card).on_hover_text("Add to playlist").clicked() {
                self.playlist_picker_track = Some(ct.clone());
            }
            ui.add_space(act_gap);
            if icon_btn(ui, "np_lyrics", Icon::Mic, act_btn_sz, 16.0, if self.show_lyrics { pal.highlight } else { pal.text_secondary }, pal.card).on_hover_text("Lyrics (L)").clicked() {
                self.show_lyrics = !self.show_lyrics;
            }
            if ct.youtube_id.is_some() {
                ui.add_space(act_gap);
                if icon_btn(ui, "np_video", Icon::Video, act_btn_sz, 16.0, pal.text_secondary, pal.card).on_hover_text("Watch video").clicked() {
                    self.watch_video(ctx, ct);
                }
            }
            ui.add_space(act_gap);
            if icon_btn(ui, "np_more", Icon::MoreVertical, act_btn_sz, 16.0, pal.text_secondary, pal.card).on_hover_text("More options").clicked() {
                self.options_track = Some((ct.clone(), None));
            }
        });

        self.draw_track_status_chips(ui, snap, pal, ct, now_s as f64, true);

        ui.add_space(8.0);
        self.draw_seek_and_transport(ui, snap, pal, ct.id.as_str(), false);

        ui.add_space(8.0);
        // Volume + utility icons row with exact width math so slider, percentage, and icons never overlap.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let has_sleep = snap.sleep_label.is_some();
            let right_count = if has_sleep { 3.0_f32 } else { 2.0_f32 };
            let right_icons_w = right_count * 26.0 + (right_count - 1.0) * 6.0;
            let pct_w = 34.0_f32;
            let mut vol = snap.volume;
            let mute_resp = icon_btn(ui, "np_mute", Icon::Volume { muted: vol <= 0.01 }, 24.0, 15.0, pal.text_secondary, pal.card)
                .on_hover_text("Mute (M) — scroll to adjust volume");
            if mute_resp.clicked() {
                self.player.set_volume(if vol <= 0.01 { 0.8 } else { 0.0 });
            }
            let slider_w = (ui.available_width() - pct_w - right_icons_w - 20.0).max(40.0);
            let slider_resp = ui.add_sized(Vec2::new(slider_w, 16.0), egui::Slider::new(&mut vol, 0.0..=1.0).show_value(false));
            if slider_resp.changed() {
                self.player.set_volume(vol);
            }
            if mute_resp.hovered() || slider_resp.hovered() {
                let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                if scroll_y.abs() > 1.0 {
                    let delta = if scroll_y > 0.0 { 0.04 } else { -0.04 };
                    self.player.set_volume((snap.volume + delta).clamp(0.0, 1.0));
                }
            }
            ui.add_sized(
                Vec2::new(pct_w, 16.0),
                egui::Label::new(
                    RichText::new(format!("{:.0}%", snap.volume * 100.0))
                        .monospace()
                        .size(10.5)
                        .color(pal.text_secondary),
                ),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let eq_col = if snap.settings.equalizer.enabled || self.eq_modal_open { pal.highlight } else { pal.text_secondary };
                if icon_btn(ui, "np_eq", Icon::Sliders, 26.0, 15.0, eq_col, pal.card).on_hover_text("Equalizer").clicked() {
                    self.eq_modal_open = !self.eq_modal_open;
                }
                if icon_btn(ui, "np_pip", Icon::Pip, 26.0, 16.0, if self.show_mini { pal.highlight } else { pal.text_secondary }, pal.card).on_hover_text("Mini player (always on top)").clicked() {
                    self.show_mini = !self.show_mini;
                }
                if let Some(ref sl) = snap.sleep_label {
                    if icon_btn(ui, "np_sleep_active", Icon::Timer, 26.0, 15.0, pal.highlight, pal.card)
                        .on_hover_text(format!("Sleep timer: {sl} — click to cancel"))
                        .clicked()
                    {
                        self.player.set_sleep_timer(0);
                        self.show_toast("Sleep timer cancelled", now_s as f64);
                    }
                }
            });
        });

        if let Some(ref cast_name) = snap.active_cast_name {
            ui.add_space(6.0);
            egui::Frame::NONE
                .fill(with_alpha(pal.card, 220))
                .stroke(Stroke::new(1.0_f32, with_alpha(pal.highlight, 130)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (ci, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        icons::paint(ui.painter(), Icon::Cast, ci.center(), 13.0, pal.highlight);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Casting to {cast_name}"))
                                    .size(12.0)
                                    .strong()
                                    .color(pal.highlight),
                            )
                            .truncate(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_btn(ui, "np_cast_stop", Icon::Close, 20.0, 11.0, pal.text_secondary, pal.surface)
                                .on_hover_text("Disconnect")
                                .clicked()
                            {
                                self.player.stop_casting();
                            }
                        });
                    });
                });
        }

        ui.add_space(12.0);
        if self.show_lyrics {
            self.draw_next_up_peek(ui, pal);
            self.draw_lyrics_panel(ui, ctx, snap, pal, ct, now_s as f64, false);
        } else if !snap.queue.is_empty() {
            self.draw_queue_section(ui, ctx, snap, pal, ct, now_s);
        }
    }

    fn draw_track_status_chips(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f64,
        sidebar_minimal: bool,
    ) {
        let info = if sidebar_minimal {
            None
        } else {
            self.player.current_stream_info()
        };
        let src = if sidebar_minimal {
            None
        } else {
            self.player.current_stream_source()
        };
        let sp = snap.settings.playback_speed;
        let has_speed = (sp - 1.0).abs() > 0.02;
        let eq = &snap.settings.equalizer;
        let has_eq = !sidebar_minimal
            && eq.enabled
            && (eq.preset != "flat"
                || eq.bands.iter().any(|b| b.abs() > 0.2)
                || eq.bass_boost.abs() > 0.2
                || eq.surround.abs() > 0.2);
        let mono = !sidebar_minimal && self.player.mono_audio();
        let bal = self.player.stereo_balance();
        let has_bal = !sidebar_minimal && !mono && bal.abs() >= 0.04;
        let cf = snap.settings.crossfade_seconds.unwrap_or(0.0);
        let has_cf = !sidebar_minimal && cf >= 0.5;
        let has_sleep = false;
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
            && !has_speed
            && !has_eq
            && !mono
            && !has_bal
            && !has_cf
            && !has_sleep
            && !has_ab
        {
            return;
        }

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);

            if let Some(ref b) = badge {
                let mut tip_parts = Vec::new();
                if let Some(ref i) = info {
                    let d = i.detail_line();
                    if !d.is_empty() {
                        tip_parts.push(d);
                    }
                    if let Some(bl) = i.byte_len {
                        tip_parts.push(format_file_size(bl));
                    }
                }
                if let Some(ref s) = src {
                    tip_parts.push(format!("Source: {s}"));
                }
                tip_parts.push("Click for Song Details".to_string());
                let is_hi = info
                    .as_ref()
                    .is_some_and(|i| i.codec == "FLAC" || i.codec == "ALAC" || i.codec == "WAV");
                if micro_chip(ui, b, is_hi, pal)
                    .on_hover_text(tip_parts.join("\n"))
                    .clicked()
                {
                    self.options_track = Some((ct.clone(), None));
                    self.options_show_info = true;
                }
            }

            if let Some(ref tag) = src_tag {
                let is_offline_tag = tag == "OFFLINE" || tag == "LOCAL";
                let tip = format!(
                    "Playback source: {} — click for Song Details",
                    src.as_deref().unwrap_or(tag)
                );
                if micro_chip(ui, tag, is_offline_tag, pal)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.options_track = Some((ct.clone(), None));
                    self.options_show_info = true;
                }
            }

            if has_speed {
                let sp_lbl = format!("{sp:.2}×")
                    .replace("0×", "×")
                    .replace(".×", "×");
                if micro_chip(ui, &sp_lbl, true, pal)
                    .on_hover_text("Playback speed — click to reset to 1.0×")
                    .clicked()
                {
                    self.player.update_settings_with(|s| s.playback_speed = 1.0);
                    self.show_toast("Playback speed reset to 1.0×", now_s);
                }
            }

            if has_eq {
                let preset_name = EQ_PRESETS
                    .iter()
                    .find(|p| p.id == eq.preset)
                    .map(|p| p.name)
                    .unwrap_or(if eq.preset.is_empty() { "Custom" } else { eq.preset.as_str() });
                if micro_chip(ui, &format!("EQ: {preset_name}"), true, pal)
                    .on_hover_text("Equalizer active — click to open Equalizer (E)")
                    .clicked()
                {
                    self.eq_modal_open = true;
                }
            }

            if mono {
                if micro_chip(ui, "MONO", true, pal)
                    .on_hover_text("Mono downmix active — click to adjust in Equalizer")
                    .clicked()
                {
                    self.eq_modal_open = true;
                }
            } else if has_bal {
                let bal_lbl = if bal < 0.0 {
                    format!("BAL L{:.0}%", (-bal) * 100.0)
                } else {
                    format!("BAL R{:.0}%", bal * 100.0)
                };
                if micro_chip(ui, &bal_lbl, true, pal)
                    .on_hover_text("Stereo balance shifted — click to adjust in Equalizer")
                    .clicked()
                {
                    self.eq_modal_open = true;
                }
            }

            if has_cf {
                let _ = micro_chip(ui, &format!("XF {cf:.0}s"), false, pal)
                    .on_hover_text(format!("Crossfade active ({cf:.1}s)"));
            }

            if has_sleep {
                if let Some(ref sl) = snap.sleep_label {
                    if micro_chip(ui, &format!("⏱ {sl} ×"), true, pal)
                        .on_hover_text("Sleep timer active — click to cancel")
                        .clicked()
                    {
                        self.player.set_sleep_timer(0);
                        self.show_toast("Sleep timer cancelled", now_s);
                    }
                }
            }

            if let Some((a, b_opt)) = snap.ab_loop {
                let lbl = match b_opt {
                    Some(b) => format!("A-B {}–{} ×", format_time(a), format_time(b)),
                    None => format!("Loop A {} ×", format_time(a)),
                };
                if micro_chip(ui, &lbl, true, pal)
                    .on_hover_text("A-B section loop active — click to clear")
                    .clicked()
                {
                    self.player.clear_ab_loop();
                    self.show_toast("A-B loop cleared.", now_s);
                }
            }
        });
    }

    fn draw_next_up_peek(&mut self, ui: &mut Ui, pal: &ThemePalette) {
        let Some(next) = self.player.next_up_track() else {
            return;
        };
        let w = ui.available_width().max(120.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
        let bg = if resp.hovered() {
            with_alpha(pal.card, 235)
        } else {
            with_alpha(pal.card, 155)
        };
        let stroke = if resp.hovered() {
            with_alpha(pal.highlight, 130)
        } else {
            with_alpha(pal.border, 130)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, stroke),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            Pos2::new(rect.left() + 8.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "NEXT",
            egui::FontId::proportional(9.5),
            pal.highlight,
        );
        let txt_left = rect.left() + 42.0;
        let txt_w = (rect.right() - txt_left - 24.0).max(40.0);
        let line = format!("{} — {}", next.title, next.artist);
        let galley = elided_galley(
            ui.painter(),
            line,
            11.5,
            if resp.hovered() { pal.text_primary } else { pal.text_secondary },
            txt_w,
            1,
        );
        ui.painter().galley(
            Pos2::new(txt_left, rect.center().y - galley.size().y * 0.5),
            galley,
            pal.text_secondary,
        );
        icons::paint(
            ui.painter(),
            Icon::SkipForward,
            Pos2::new(rect.right() - 12.0, rect.center().y),
            11.0,
            if resp.hovered() { pal.highlight } else { pal.text_secondary },
        );
        if resp
            .on_hover_text(format!("Up next: {} — {} (click to skip now)", next.title, next.artist))
            .clicked()
        {
            self.player.next_track();
        }
        ui.add_space(6.0);
    }

    fn draw_queue_section(&mut self, ui: &mut Ui, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette, ct: &Track, now_s: f32) {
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
            ui.label(RichText::new(q_hdr).size(11.0).strong().color(pal.text_secondary))
                .on_hover_text(format!("Track {pos_1} of {} in queue", snap.queue.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "q_clear_btn", Icon::Trash, 24.0, 12.5, pal.text_secondary, pal.card)
                    .on_hover_text("Clear queue")
                    .clicked()
                {
                    self.player.clear_queue();
                }
                if icon_btn(ui, "q_shuffle_btn", Icon::Shuffle, 24.0, 12.5, pal.text_secondary, pal.card)
                    .on_hover_text("Shuffle up next")
                    .clicked()
                {
                    self.player.shuffle_queue();
                }
                if icon_btn(ui, "q_save_btn", Icon::ListPlus, 24.0, 12.5, if self.saving_queue_open { pal.highlight } else { pal.text_secondary }, pal.card)
                    .on_hover_text("Save queue as playlist")
                    .clicked()
                {
                    self.saving_queue_open = !self.saving_queue_open;
                    if self.saving_queue_open && self.saving_queue_name.is_empty() {
                        self.saving_queue_name = "Up Next Mix".into();
                    }
                }
                if icon_btn(
                    ui,
                    "q_filter_btn",
                    Icon::Search,
                    24.0,
                    12.5,
                    if self.queue_filter_open || !self.queue_filter.is_empty() { pal.highlight } else { pal.text_secondary },
                    pal.card,
                )
                .on_hover_text("Filter Up Next queue")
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
                    egui::TextEdit::singleline(&mut self.queue_filter)
                        .hint_text("Filter queue...")
                        .desired_width((ui.available_width() - 32.0).max(80.0)),
                );
                if !self.queue_filter.is_empty()
                    && icon_btn(ui, "q_flt_clr", Icon::Close, 22.0, 11.5, pal.text_secondary, pal.card).clicked()
                {
                    self.queue_filter.clear();
                }
            });
        }
        if self.saving_queue_open {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.saving_queue_name)
                        .hint_text("Playlist name...")
                        .desired_width((ui.available_width() - 62.0).max(80.0)),
                );
                if pill_btn(ui, "Save", true, pal).clicked() {
                    let name = self.saving_queue_name.clone();
                    self.player.save_queue_as_playlist(&name);
                    self.saving_queue_name.clear();
                    self.saving_queue_open = false;
                    self.show_toast("Saved queue as playlist!", now_s as f64);
                }
            });
        }
        ui.add_space(6.0);
        self.draw_queue_list(ui, ctx, snap, pal, ct, now_s);
    }

    fn draw_seek_and_transport(&mut self, ui: &mut Ui, snap: &UiSnapshot, pal: &ThemePalette, tid: &str, large: bool) {
        let (live_t, live_d) = self.player.live_timing(snap.duration);
        let display_time = self.scrubbing_time.unwrap_or(live_t);
        let pct = if live_d > 0.0 { (display_time / live_d).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let (bar_rect, bar_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::click_and_drag());
        let cy = bar_rect.center().y;
        let bar_hov_t = ui.ctx().animate_bool(
            Id::new(("seek_hov", tid, large)),
            bar_resp.hovered() || bar_resp.dragged(),
        );
        let track_half_h = 2.0 + 1.1 * bar_hov_t;
        ui.painter().rect_filled(Rect::from_min_max(Pos2::new(bar_rect.left(), cy - track_half_h), Pos2::new(bar_rect.right(), cy + track_half_h)), CornerRadius::same(3), with_alpha(pal.text_primary, 38));
        let fill_x = bar_rect.left() + bar_rect.width() * pct;
        ui.painter().rect_filled(Rect::from_min_max(Pos2::new(bar_rect.left(), cy - track_half_h), Pos2::new(fill_x, cy + track_half_h)), CornerRadius::same(3), pal.highlight);
        if snap.is_playing && !snap.settings.reduced_motion && pct > 0.002 {
            let now_bar = ui.input(|i| i.time) as f32;
            let pulse = (now_bar * 3.4).sin() * 0.5 + 0.5;
            ui.painter().circle_filled(
                Pos2::new(fill_x, cy),
                5.0 + pulse * 3.2 + bar_hov_t * 2.0,
                with_alpha(pal.highlight, (42.0 + pulse * 44.0) as u8),
            );
            ui.painter().circle_filled(Pos2::new(fill_x, cy), 3.0 + bar_hov_t * 2.5, pal.highlight);
        } else if bar_hov_t > 0.02 {
            ui.painter().circle_filled(Pos2::new(fill_x, cy), 3.0 + bar_hov_t * 2.5, pal.highlight);
        }
        // Visual A-B section loop overlay on seekbar
        if let Some((a_sec, b_opt)) = snap.ab_loop {
            if live_d > 0.0 {
                let ax = bar_rect.left() + bar_rect.width() * (a_sec / live_d).clamp(0.0, 1.0) as f32;
                let loop_col = Color32::from_rgb(250, 204, 21);
                if let Some(b_sec) = b_opt {
                    let bx = bar_rect.left() + bar_rect.width() * (b_sec / live_d).clamp(0.0, 1.0) as f32;
                    ui.painter().rect_filled(
                        Rect::from_min_max(Pos2::new(ax.min(bx), cy - 3.0), Pos2::new(ax.max(bx), cy + 3.0)),
                        CornerRadius::same(2),
                        with_alpha(loop_col, 175),
                    );
                    ui.painter().line_segment([Pos2::new(bx, cy - 6.0), Pos2::new(bx, cy + 6.0)], Stroke::new(2.0_f32, loop_col));
                }
                ui.painter().line_segment([Pos2::new(ax, cy - 6.0), Pos2::new(ax, cy + 6.0)], Stroke::new(2.0_f32, loop_col));
            }
        }
        // Visual Track Bookmarks (cyan pins on seekbar; hover for label, click to jump)
        if live_d > 0.0 && !snap.current_bookmarks.is_empty() {
            let pin_col = Color32::from_rgb(56, 189, 248);
            for (bi, bm) in snap.current_bookmarks.iter().enumerate() {
                let bx = bar_rect.left() + bar_rect.width() * (bm.time_sec / live_d).clamp(0.0, 1.0) as f32;
                let pin_r = Rect::from_center_size(Pos2::new(bx, cy), Vec2::new(10.0, 14.0));
                let pin_resp = ui.interact(pin_r, Id::new(("bm_pin", tid, bi, large)), Sense::click());
                ui.painter().line_segment([Pos2::new(bx, cy - 5.5), Pos2::new(bx, cy + 5.5)], Stroke::new(2.0_f32, pin_col));
                ui.painter().circle_filled(Pos2::new(bx, cy - 5.5), 2.5, pin_col);
                if pin_resp.on_hover_text(format!("Bookmark: {} (click to jump)", bm.label)).clicked() {
                    self.player.seek_to(bm.time_sec);
                }
            }
        }
        if bar_resp.hovered() || bar_resp.dragged() {
            if live_d > 0.0 && bar_rect.width() > 20.0 {
                if let Some(ptr) = bar_resp
                    .hover_pos()
                    .or_else(|| bar_resp.interact_pointer_pos())
                {
                    let hx = ptr.x.clamp(bar_rect.left(), bar_rect.right());
                    let hover_t = (((hx - bar_rect.left()) / bar_rect.width()).clamp(0.0, 1.0) as f64)
                        * live_d;
                    if !bar_resp.dragged() {
                        ui.painter().line_segment(
                            [Pos2::new(hx, cy - 5.0), Pos2::new(hx, cy + 5.0)],
                            Stroke::new(1.5_f32, with_alpha(pal.text_primary, 170)),
                        );
                    }
                    let near_bm = snap.current_bookmarks.iter().find(|bm| {
                        let bx = bar_rect.left()
                            + bar_rect.width() * (bm.time_sec / live_d).clamp(0.0, 1.0) as f32;
                        (bx - hx).abs() <= 7.0
                    });
                    let tip_txt = match near_bm {
                        Some(bm) if !bm.label.is_empty() && bm.label != format_time(bm.time_sec) => {
                            format!("{} · {}", format_time(hover_t), bm.label)
                        }
                        _ => format_time(hover_t),
                    };
                    let tip_painter = ui.ctx().layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        Id::new(("seek_hover_tip", tid, large)),
                    ));
                    let galley = tip_painter.layout_no_wrap(
                        tip_txt,
                        egui::FontId::monospace(10.5),
                        pal.text_primary,
                    );
                    let pw = galley.size().x + 12.0;
                    let ph = 20.0_f32;
                    let cx = hx.clamp(
                        bar_rect.left() + pw * 0.5,
                        (bar_rect.right() - pw * 0.5).max(bar_rect.left() + pw * 0.5),
                    );
                    let pill_r = Rect::from_center_size(
                        Pos2::new(cx, bar_rect.top() - ph * 0.5 - 4.0),
                        Vec2::new(pw, ph),
                    );
                    tip_painter.rect_filled(pill_r, CornerRadius::same(6), with_alpha(pal.surface, 242));
                    tip_painter.rect_stroke(
                        pill_r,
                        CornerRadius::same(6),
                        Stroke::new(1.0_f32, with_alpha(pal.highlight, 150)),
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
        }
        if live_d > 0.0 {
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

        ui.horizontal(|ui| {
            ui.label(RichText::new(format_time(display_time)).monospace().size(11.0).color(pal.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dur_txt = if self.show_remaining_time && live_d > 0.0 {
                    format!("-{}", format_time((live_d - display_time).max(0.0)))
                } else {
                    format_time(live_d)
                };
                if ui
                    .add(
                        egui::Label::new(RichText::new(dur_txt).monospace().size(11.0).color(pal.text_secondary))
                            .sense(Sense::click()),
                    )
                    .on_hover_text("Click to toggle remaining / total time")
                    .clicked()
                {
                    self.show_remaining_time = !self.show_remaining_time;
                }
            });
        });

        ui.add_space(6.0);
        // Zero item_spacing inside the transport row so button spacing and centering are exact.
        let group_w = if large { 340.0 } else { 212.0 };
        let lead = ((ui.available_width() - group_w) * 0.5).max(0.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(lead);
            let shuf_tip = if snap.is_smart_shuffle {
                "Smart Shuffle is on (click to turn off)"
            } else if snap.is_shuffle {
                "Shuffle is on (click for Smart Shuffle)"
            } else {
                "Shuffle is off (click for Shuffle)"
            };
            let shuf_resp = icon_btn(
                ui,
                ("tr_shuf", tid, large),
                Icon::Shuffle,
                30.0,
                16.0,
                if snap.is_shuffle { pal.highlight } else { pal.text_secondary },
                pal.card,
            )
            .on_hover_text(shuf_tip);
            if snap.is_smart_shuffle {
                ui.painter().text(
                    Pos2::new(shuf_resp.rect.right() - 4.0, shuf_resp.rect.top() + 5.0),
                    egui::Align2::CENTER_CENTER,
                    "✦",
                    egui::FontId::proportional(9.5),
                    pal.highlight,
                );
            }
            if shuf_resp.clicked() {
                let msg = self.player.cycle_shuffle_mode();
                self.show_toast(msg, ui.input(|i| i.time));
            }
            if large {
                ui.add_space(8.0);
                if pill_btn(ui, "-10s", false, pal).on_hover_text("Back 10 seconds").clicked() {
                    self.player.seek_to((live_t - 10.0).max(0.0));
                }
            }
            ui.add_space(10.0);
            if icon_btn(ui, ("tr_prev", tid, large), Icon::SkipBack, 32.0, if large { 22.0 } else { 19.0 }, pal.text_primary, pal.card).clicked() {
                self.player.previous_track();
            }
            ui.add_space(12.0);
            let pp = if snap.is_playing { Icon::Pause } else { Icon::Play };
            if accent_circle_btn(ui, ("tr_pp", tid, large), pp, if large { 52.0 } else { 44.0 }, pal).clicked() {
                self.player.toggle_play();
            }
            ui.add_space(12.0);
            if icon_btn(ui, ("tr_next", tid, large), Icon::SkipForward, 32.0, if large { 22.0 } else { 19.0 }, pal.text_primary, pal.card).clicked() {
                self.player.next_track();
            }
            if large {
                ui.add_space(10.0);
                if pill_btn(ui, "+10s", false, pal).on_hover_text("Forward 10 seconds").clicked() {
                    self.player.seek_to((live_t + 10.0).min(live_d.max(0.0)));
                }
            }
            ui.add_space(if large { 8.0 } else { 10.0 });
            let rep_col = if snap.repeat_mode != RepeatMode::Off { pal.text_primary } else { pal.text_secondary };
            if icon_btn(ui, ("tr_rep", tid, large), Icon::Repeat { one: snap.repeat_mode == RepeatMode::One }, 30.0, 16.0, rep_col, pal.card).clicked() {
                self.player.toggle_repeat_mode();
            }
        });
    }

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
                    job.append(
                        &w.text,
                        0.0,
                        egui::TextFormat::simple(font.clone(), sung_col),
                    );
                } else if prog <= 0.02 {
                    job.append(
                        &w.text,
                        0.0,
                        egui::TextFormat::simple(font.clone(), unsung_col),
                    );
                } else {
                    // Partial word fill: split at character boundary for smooth karaoke sweep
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

        // Line-timed LRC without word tags: smooth character-level sweep using natural singing pace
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

    #[allow(clippy::too_many_arguments)]
    fn draw_lyrics_panel(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f64,
        large: bool,
    ) {
        let state = self.lyrics_state.lock().unwrap().clone_or_extract();
        let offset = *self
            .lyrics_offsets
            .entry(ct.id.clone())
            .or_insert_with(|| self.player.lyric_offset(&ct.id));
        let (live_t, live_d) = self.player.live_timing(snap.duration);

        // Matches LyricsPanel.tsx:138-141: positive offset shows lyrics later, +0.15s visual lead
        let lyric_time = live_t - offset as f64 + 0.15;
        let word_time = live_t - offset as f64 + 0.05;
        let active_idx = active_line_index(&state.lines, lyric_time);
        let is_word_synced = has_word_timings(&state.lines);
        let is_synced = has_synced_timings(&state.lines);

        ui.horizontal(|ui| {
            let mode_lbl = if is_word_synced {
                "WORD-BY-WORD LYRICS"
            } else if is_synced {
                "SYNCED LYRICS"
            } else {
                "LYRICS"
            };
            ui.label(RichText::new(mode_lbl).size(11.0).strong().color(pal.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, ("lyr_full", large), Icon::Maximize, 24.0, 13.0, pal.text_secondary, pal.card)
                    .on_hover_text("Fullscreen lyrics")
                    .clicked()
                {
                    self.extra.lyrics_fullscreen = true;
                }
                if icon_btn(ui, ("lyr_edit", large), Icon::Edit, 24.0, 13.0, pal.text_secondary, pal.card)
                    .on_hover_text("Switch lyrics version or paste custom .lrc")
                    .clicked()
                {
                    self.open_lyrics_manager(ctx, ct, live_d);
                }
                if icon_btn(ui, ("lyr_refresh", large), Icon::Refresh, 24.0, 13.0, pal.text_secondary, pal.card)
                    .on_hover_text("Re-fetch lyrics")
                    .clicked()
                {
                    {
                        let mut g = self.lyrics_state.lock().unwrap();
                        g.track_id.clear();
                        g.duration_rounded = 0;
                    }
                    self.ensure_lyrics_loaded(ct, live_d, ctx);
                }
                if !state.lines.is_empty()
                    && icon_btn(ui, ("lyr_share", large), Icon::Share, 24.0, 13.0, pal.text_secondary, pal.card)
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
                if !state.lines.is_empty()
                    && icon_btn(ui, ("lyr_copy", large), Icon::Copy, 24.0, 13.0, if now_s < self.lyrics_copied_until { pal.highlight } else { pal.text_secondary }, pal.card)
                        .on_hover_text("Copy lyrics")
                        .clicked()
                {
                    ctx.copy_text(strip_lrc_timestamps(&state.lines));
                    self.lyrics_copied_until = now_s + 2.0;
                }
                if is_synced
                    && icon_btn(ui, ("lyr_follow", large), Icon::LocateFixed, 24.0, 14.0, if self.lyrics_follow { pal.highlight } else { pal.text_secondary }, pal.card)
                        .on_hover_text("Auto-follow active lyric line")
                        .clicked()
                {
                    self.lyrics_follow = !self.lyrics_follow;
                    if self.lyrics_follow {
                        self.lyrics_follow_paused_until = 0.0;
                        self.lyrics_last_scrolled = (String::new(), None);
                    }
                }
                if !state.lines.is_empty() {
                    if ui.small_button("A+").on_hover_text("Larger lyrics text").clicked() {
                        self.lyrics_panel_scale = (self.lyrics_panel_scale + 0.1).min(1.5);
                    }
                    if ui.small_button("A-").on_hover_text("Smaller lyrics text").clicked() {
                        self.lyrics_panel_scale = (self.lyrics_panel_scale - 0.1).max(0.75);
                    }
                }
                if is_synced {
                    if ui.small_button("+0.5s").on_hover_text("Show lyrics later").clicked() {
                        let next = ((offset + 0.5) * 10.0).round() / 10.0;
                        self.lyrics_offsets.insert(ct.id.clone(), next);
                        self.player.set_lyric_offset(&ct.id, next);
                    }
                    let timing_lbl = if offset.abs() < 0.05 {
                        "Timing".to_string()
                    } else {
                        format!("{offset:+.1}s")
                    };
                    ui.label(RichText::new(timing_lbl).size(11.0).color(pal.text_secondary));
                    if ui.small_button("-0.5s").on_hover_text("Show lyrics earlier").clicked() {
                        let next = ((offset - 0.5) * 10.0).round() / 10.0;
                        self.lyrics_offsets.insert(ct.id.clone(), next);
                        self.player.set_lyric_offset(&ct.id, next);
                    }
                }
            });
        });

        ui.add_space(6.0);
        if state.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Fetching lyrics...").size(12.5).color(pal.text_secondary));
            });
            return;
        }
        if state.lines.is_empty() {
            ui.label(RichText::new("No synced or plain lyrics found for this song.").size(12.5).color(pal.text_secondary));
            ui.add_space(6.0);
            if pill_btn(ui, "Search / Paste Custom Lyrics", false, pal).clicked() {
                self.open_lyrics_manager(ctx, ct, live_d);
            }
            return;
        }

        let follow_paused = now_s < self.lyrics_follow_paused_until;
        if is_synced && self.lyrics_follow && follow_paused {
            ui.horizontal(|ui| {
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

        let scroll_out = egui::ScrollArea::vertical().id_salt(("lyrics_scroll", &ct.id, large)).show(ui, |ui| {
            for (i, line) in state.lines.iter().enumerate() {
                let is_active = active_idx == Some(i);
                let is_past = active_idx.is_some_and(|a| i < a);
                let base_sz = if large {
                    if is_active { 26.0 } else { 19.5 }
                } else if is_active {
                    16.5
                } else {
                    13.5
                };
                let sz = (base_sz * self.lyrics_panel_scale).clamp(11.0, 42.0);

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
                        with_alpha(pal.text_primary, 118)
                    } else {
                        with_alpha(pal.text_secondary, 155)
                    };
                    ui.add(
                        egui::Label::new(RichText::new(&line.text).strong().size(sz).color(col))
                            .wrap()
                            .sense(Sense::click()),
                    )
                };

                if is_active && need_scroll {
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
                ui.add_space(if large { 12.0 } else { 8.0 });
            }
        });

        // Pause auto-follow for 6s when user manually scrolls the lyrics list (matching LyricsPanel.tsx:183-193)
        if is_synced && self.lyrics_follow && ui.rect_contains_pointer(scroll_out.inner_rect) {
            let wheel_y = ctx.input(|i| i.smooth_scroll_delta.y);
            if wheel_y.abs() > 1.5 {
                self.lyrics_follow_paused_until = now_s + 6.0;
            }
        }
    }

    fn draw_queue_list(&mut self, ui: &mut Ui, ctx: &egui::Context, snap: &UiSnapshot, pal: &ThemePalette, ct: &Track, now_s: f32) {
        let q_flt = self.queue_filter.trim().to_ascii_lowercase();
        let offline_only = self.player.offline_only();
        let all_q_visible = !offline_only
            || snap
                .queue
                .iter()
                .all(|t| self.player.is_song_available_offline(t));
        let allow_drag = q_flt.is_empty() && all_q_visible && snap.queue.len() > 1;
        let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if !allow_drag
            || esc_pressed
            || self.queue_drag_idx.is_some_and(|i| i >= snap.queue.len())
        {
            self.queue_drag_idx = None;
        }
        let pointer_pos = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
        let primary_down = ctx.input(|i| i.pointer.primary_down());
        let mut drop_slot: Option<(usize, f32, f32, f32)> = None;
        let mut first_vis_row: Option<(usize, Rect)> = None;
        let mut last_vis_row: Option<(usize, Rect)> = None;

        egui::ScrollArea::vertical().id_salt("up_next_queue").show(ui, |ui| {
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
                let is_dragged_src = self.queue_drag_idx == Some(idx);

                ui.push_id(("q_row", idx, &q_track.id), |ui| {
                    let rw = ui.available_width().max(180.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 58.0), Sense::hover());
                    if !ui.is_rect_visible(r.expand(220.0)) {
                        return;
                    }
                    let q_tex = q_track.cover_url.as_deref().and_then(|u| self.covers.get(ctx, u)).map(|(t, _)| t);
                    let hovered = ui.rect_contains_pointer(r);
                    if is_dragged_src {
                        ui.painter().rect_filled(r, CornerRadius::same(8), with_alpha(pal.highlight, 34));
                        ui.painter().rect_stroke(
                            r,
                            CornerRadius::same(8),
                            Stroke::new(1.0_f32, with_alpha(pal.highlight, 155)),
                            egui::StrokeKind::Inside,
                        );
                    } else if is_cur {
                        ui.painter().rect_filled(r, CornerRadius::same(8), pal.card);
                    } else if hovered {
                        ui.painter().rect_filled(r, CornerRadius::same(8), with_alpha(pal.card, 160));
                    }

                    let mut grip_started = false;
                    let left_pad = if allow_drag {
                        let grip_r = Rect::from_min_max(r.left_top(), Pos2::new(r.left() + 18.0, r.bottom()));
                        let grip_resp = ui.interact(grip_r, Id::new(("q_grip", idx, &q_track.id)), Sense::click_and_drag());
                        let grip_col = if is_dragged_src {
                            pal.highlight
                        } else if grip_resp.hovered() || hovered {
                            pal.text_primary
                        } else {
                            with_alpha(pal.text_secondary, 105)
                        };
                        paint_drag_grip(ui.painter(), grip_r.center(), grip_col);
                        if grip_resp.hovered() && self.queue_drag_idx.is_none() {
                            ctx.set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        if grip_resp.on_hover_text("Drag to reorder").drag_started() {
                            grip_started = true;
                        }
                        18.0
                    } else {
                        0.0
                    };

                    let click_area = Rect::from_min_max(
                        Pos2::new(r.left() + left_pad, r.top()),
                        Pos2::new(r.right() - 78.0, r.bottom()),
                    );
                    let click_sense = if allow_drag { Sense::click_and_drag() } else { Sense::click() };
                    let click_resp = ui.interact(click_area, Id::new(("q_click", idx, &q_track.id)), click_sense);

                    if allow_drag && self.queue_drag_idx.is_none() {
                        let row_dragged = click_resp.dragged()
                            && ctx.input(|i| {
                                i.pointer
                                    .press_origin()
                                    .zip(i.pointer.interact_pos())
                                    .is_some_and(|(o, p)| (p - o).length() >= 6.0)
                            });
                        if grip_started || row_dragged {
                            self.queue_drag_idx = Some(idx);
                        }
                    }

                    let art_r = Rect::from_min_size(r.left_top() + Vec2::new(left_pad + 4.0, 11.0), Vec2::splat(36.0));
                    paint_rounded_cover(ui.painter(), art_r, 6.0, q_tex.as_ref(), pal.card, pal.text_secondary);
                    if is_cur && snap.is_playing {
                        ui.painter().rect_filled(art_r, CornerRadius::same(6), Color32::from_black_alpha(135));
                        paint_eq_bars(ui.painter(), art_r.center(), pal.on_dark(), now_s);
                    }

                    let t_left = art_r.right() + 10.0;
                    let t_w = (click_area.right() - t_left - 4.0).max(50.0);
                    let t_col = if is_cur { pal.highlight } else { pal.text_primary };
                    let tg = elided_galley(ui.painter(), q_track.title.clone(), 13.0, t_col, t_w, 2);
                    let is_smart_sug = snap.smart_suggested_ids.contains(&q_track.id);
                    let artist_line = if is_smart_sug {
                        format!("✦ Suggested · {}", q_track.artist)
                    } else {
                        q_track.artist.clone()
                    };
                    let ag_col = if is_smart_sug { pal.highlight } else { pal.text_secondary };
                    let ag = elided_galley(ui.painter(), artist_line, 11.5, ag_col, t_w, 1);
                    // Title and artist stay centred whether the title needs one line or two.
                    let top = r.top() + ((r.height() - tg.size().y - 16.0) * 0.5).max(2.0);
                    let t_clip = Rect::from_min_size(Pos2::new(t_left, top), Vec2::new(t_w, tg.size().y));
                    let a_clip = Rect::from_min_size(Pos2::new(t_left, t_clip.bottom()), Vec2::new(t_w, 16.0));
                    ui.painter().with_clip_rect(t_clip).galley(t_clip.left_top(), tg, t_col);
                    ui.painter().with_clip_rect(a_clip).galley(a_clip.left_top(), ag, ag_col);

                    if self.queue_drag_idx.is_some() {
                        if first_vis_row.is_none() {
                            first_vis_row = Some((idx, r));
                        }
                        last_vis_row = Some((idx, r));
                        if let Some(pp) = pointer_pos {
                            if pp.y >= r.top() - 2.0
                                && pp.y <= r.bottom() + 2.0
                                && pp.x >= r.left() - 28.0
                                && pp.x <= r.right() + 28.0
                            {
                                let after = pp.y > r.center().y;
                                let raw_slot = if after { idx + 1 } else { idx };
                                let line_y = if after { r.bottom() + 1.0 } else { r.top() - 1.0 };
                                drop_slot = Some((raw_slot, line_y, r.left(), r.right()));
                            }
                        }
                    } else if hovered {
                        self.note_hovered_track(ctx, snap, q_track, now_s as f64);
                        if idx > 0
                            && paint_action_icon_at(ui, ("q_up", idx, &q_track.id), Pos2::new(r.right() - 62.0, r.center().y), Icon::ArrowUp, pal.text_secondary, pal.card, "Move up").clicked()
                        {
                            self.player.move_queue_track(idx, idx - 1);
                        }
                        if idx + 1 < snap.queue.len()
                            && paint_action_icon_at(ui, ("q_dn", idx, &q_track.id), Pos2::new(r.right() - 40.0, r.center().y), Icon::ArrowDown, pal.text_secondary, pal.card, "Move down").clicked()
                        {
                            self.player.move_queue_track(idx, idx + 1);
                        }
                        if paint_action_icon_at(ui, ("q_rm", idx, &q_track.id), Pos2::new(r.right() - 16.0, r.center().y), Icon::Close, pal.text_secondary, pal.card, "Remove from queue").clicked()
                        {
                            self.player.remove_from_queue(idx);
                        }
                    }
                    if self.queue_drag_idx.is_none() && click_resp.clicked() {
                        self.player.play_queue_index(idx);
                    }
                    if self.queue_drag_idx.is_none() && click_resp.secondary_clicked() {
                        self.open_context_menu(
                            ctx,
                            click_resp.rect.center(),
                            ContextMenuTarget::QueueItem {
                                idx,
                                track: q_track.clone(),
                            },
                        );
                    }
                });
                ui.add_space(2.0);
            }

            if let Some(from_idx) = self.queue_drag_idx {
                if drop_slot.is_none() {
                    if let Some(pp) = pointer_pos {
                        if let Some((fi, fr)) = first_vis_row {
                            if pp.y < fr.top() && pp.y >= fr.top() - 32.0 && pp.x >= fr.left() - 28.0 && pp.x <= fr.right() + 28.0 {
                                drop_slot = Some((fi, fr.top() - 1.0, fr.left(), fr.right()));
                            }
                        }
                        if drop_slot.is_none() {
                            if let Some((li, lr)) = last_vis_row {
                                if pp.y > lr.bottom() && pp.y <= lr.bottom() + 32.0 && pp.x >= lr.left() - 28.0 && pp.x <= lr.right() + 28.0 {
                                    drop_slot = Some((li + 1, lr.bottom() + 1.0, lr.left(), lr.right()));
                                }
                            }
                        }
                    }
                }
                if let Some((raw_slot, line_y, l, r)) = drop_slot {
                    if compute_reorder_target(from_idx, raw_slot, snap.queue.len()).is_some() {
                        paint_dnd_insertion_line(ui.painter(), l, r, line_y, pal.highlight);
                    }
                }
            }
        });

        if let Some(from_idx) = self.queue_drag_idx {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            if let (Some(pp), Some(trk)) = (pointer_pos, snap.queue.get(from_idx)) {
                paint_dnd_floating_badge(ctx, pp, &trk.title, &trk.artist, pal);
            }
            if !primary_down {
                if let Some((raw_slot, _, _, _)) = drop_slot {
                    if let Some(to_idx) = compute_reorder_target(from_idx, raw_slot, snap.queue.len()) {
                        self.player.reorder_queue_item(from_idx, to_idx);
                    }
                }
                self.queue_drag_idx = None;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_expanded_player(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        cover_tex: Option<&CoverArt>,
        art_pal: Option<ArtPalette>,
        now_s: f32,
    ) {
        let Some(ref ct) = snap.current_track else {
            self.expanded_player = false;
            self.expanded_drag_y = 0.0;
            return;
        };
        let outer_rect = ui.max_rect();
        // Background drag-down-to-minimize gesture (placed before foreground widgets so buttons/sliders/scrolls keep priority)
        let bg_drag = ui.interact(outer_rect, Id::new("exp_bg_drag_down"), Sense::drag());
        if bg_drag.dragged() {
            self.expanded_drag_y = (self.expanded_drag_y + bg_drag.drag_delta().y)
                .clamp(0.0, outer_rect.height() * 0.75);
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if bg_drag.drag_stopped() {
            let vy = ctx.input(|i| i.pointer.velocity().y);
            if self.expanded_drag_y >= 85.0 || (self.expanded_drag_y >= 22.0 && vy >= 380.0) {
                self.expanded_player = false;
                self.expanded_drag_y = 0.0;
                return;
            }
        } else if self.expanded_drag_y > 0.5 {
            self.expanded_drag_y *= 0.72;
            if self.expanded_drag_y < 0.8 {
                self.expanded_drag_y = 0.0;
            } else {
                ctx.request_repaint();
            }
        }

        let drag_off = self.expanded_drag_y;
        let rect = outer_rect.translate(Vec2::new(0.0, drag_off));
        let mut sheet_ui = if drag_off > 0.5 {
            ui.new_child(egui::UiBuilder::new().max_rect(rect))
        } else {
            ui.new_child(egui::UiBuilder::new().max_rect(outer_rect))
        };
        let ui = &mut sheet_ui;

        if snap.settings.album_art_colors.unwrap_or(true) {
            if let Some(ap) = art_pal {
                // Matches NowPlayingScreen.tsx:313 multi-stop album art tint + ambient cover glow
                let mid_y = rect.top() + rect.height() * 0.36;
                let top_r = Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), mid_y));
                let bot_r = Rect::from_min_max(Pos2::new(rect.left(), mid_y), rect.right_bottom());
                let tint = pal.art_tint(ap.dark, ap.rgb);
                let mid_col = blend(tint, pal.primary, 0.22);
                paint_vertical_gradient(ui.painter(), top_r, tint, mid_col);
                paint_vertical_gradient(ui.painter(), bot_r, mid_col, pal.primary);
                ui.painter().circle_filled(
                    Pos2::new(rect.left() + rect.width() * 0.28, rect.top() + rect.height() * 0.44),
                    rect.height() * 0.42,
                    with_alpha(ap.rgb, 30),
                );
            }
        }

        // Centered drag-down pill handle at top
        let pill_w = 46.0;
        let pill_h = 4.5;
        let pill_rect = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.top() + 10.0),
            Vec2::new(pill_w, pill_h),
        );
        let pill_hit = pill_rect.expand2(Vec2::new(40.0, 8.0));
        let pill_resp = ui.interact(pill_hit, Id::new("exp_pill_handle"), Sense::click_and_drag());
        if pill_resp.dragged() {
            self.expanded_drag_y = (self.expanded_drag_y + pill_resp.drag_delta().y)
                .clamp(0.0, outer_rect.height() * 0.75);
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if pill_resp.drag_stopped() {
            let vy = ctx.input(|i| i.pointer.velocity().y);
            if self.expanded_drag_y >= 85.0 || (self.expanded_drag_y >= 22.0 && vy >= 380.0) {
                self.expanded_player = false;
                self.expanded_drag_y = 0.0;
                return;
            }
        } else if pill_resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        let pill_alpha = if drag_off >= 85.0 {
            240
        } else if pill_resp.hovered() || drag_off > 1.0 {
            185
        } else {
            95
        };
        ui.painter().rect_filled(
            pill_rect,
            CornerRadius::same(3),
            Color32::from_white_alpha(pill_alpha),
        );
        if drag_off >= 85.0 {
            ui.painter().text(
                Pos2::new(rect.center().x, rect.top() + 24.0),
                egui::Align2::CENTER_TOP,
                "Release to minimize",
                egui::FontId::proportional(11.0),
                pal.text_secondary,
            );
        }
        pill_resp.on_hover_text("Drag down to minimize");

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.label(RichText::new("NOW PLAYING").size(12.0).strong().color(pal.text_secondary));
            if let Some(ref sl) = snap.sleep_label {
                ui.add_space(8.0);
                if pill_btn(ui, &format!("⏱ {sl} ×"), true, pal)
                    .on_hover_text("Click to cancel sleep timer")
                    .clicked()
                {
                    self.player.set_sleep_timer(0);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(24.0);
                if icon_btn(ui, "exp_stop_close", Icon::Close, 34.0, 16.0, pal.text_secondary, pal.card)
                    .on_hover_text("Stop & close track")
                    .clicked()
                {
                    self.expanded_player = false;
                    self.player.stop_playback();
                }
                if icon_btn(ui, "exp_close", Icon::Minimize, 34.0, 18.0, pal.text_primary, pal.card)
                    .on_hover_text("Exit fullscreen player (F)")
                    .clicked()
                {
                    self.expanded_player = false;
                }
            });
        });

        ui.add_space(12.0);
        let body_h = (ui.available_height() - if self.expanded_show_sleep { 166.0 } else { 156.0 }).max(220.0);
        let col_w = ((ui.available_width() - 80.0) * 0.5).max(260.0);
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.allocate_ui_with_layout(Vec2::new(col_w, body_h), Layout::top_down(Align::Center), |ui| {
                let vr = (col_w * 0.31).clamp(96.0, 152.0);
                let dr_h = vr * 2.24;
                let (dr, dr_resp) = ui.allocate_exact_size(Vec2::new(col_w, dr_h), Sense::click());
                let halo = art_pal.map(|a| a.accent).unwrap_or(pal.highlight);
                let cover_scale = if snap.settings.reduced_motion {
                    1.0_f32
                } else {
                    let elapsed = (now_s as f64 - self.cover_pop_at).max(0.0) as f32;
                    let pop_p = (elapsed / 0.18).clamp(0.0, 1.0);
                    let pop_e = 1.0 - (1.0 - pop_p).powi(3);
                    0.94 + 0.06 * pop_e
                };
                if self.square_cover_art {
                    let side = (vr * 1.92 * cover_scale).min(col_w - 16.0).min(dr_h - 14.0);
                    let sq = Rect::from_center_size(dr.center(), Vec2::splat(side));
                    if snap.is_playing {
                        ui.painter().rect_filled(sq.expand(5.0), CornerRadius::same(25), with_alpha(halo, 34));
                    }
                    paint_rounded_cover(ui.painter(), sq, 20.0, cover_tex, pal.card, pal.text_secondary);
                    ui.painter().rect_stroke(
                        sq,
                        CornerRadius::same(20),
                        Stroke::new(1.0_f32, with_alpha(if snap.is_playing { halo } else { pal.border }, 90)),
                        egui::StrokeKind::Inside,
                    );
                } else {
                    paint_spinning_vinyl(ui.painter(), dr.center(), vr * cover_scale, self.vinyl_angle, cover_tex, halo, pal.card, pal.primary, snap.is_playing, now_s * 1.6);
                }
                if (now_s as f64) < self.heart_pop_until {
                    let rem = ((self.heart_pop_until - now_s as f64) / 0.85).clamp(0.0, 1.0) as f32;
                    let sz = 54.0 + (1.0 - rem) * 32.0;
                    icons::paint(ui.painter(), Icon::Heart { filled: true }, dr.center(), sz, with_alpha(pal.highlight, (rem * 245.0) as u8));
                    ctx.request_repaint_after(std::time::Duration::from_millis(33));
                }
                if dr_resp.on_hover_text("Double-click artwork to like/unlike").double_clicked() {
                    let was_fav = snap.favorites.iter().any(|id| id == &ct.id);
                    self.player.toggle_favorite(ct);
                    if !was_fav {
                        self.heart_pop_until = now_s as f64 + 0.85;
                    }
                    self.show_toast(
                        if was_fav { "Removed from Favorites" } else { "Added to Favorites" },
                        now_s as f64,
                    );
                }
                let vis = snap.settings.visualizer_mode.as_str();
                if !snap.settings.reduced_motion && snap.is_playing {
                    if vis == "ring" {
                        paint_ring_visualizer(ui.painter(), dr.center(), vr, &self.player.spectrum_bars(), halo);
                    } else if vis == "orbit" {
                        paint_orbit_visualizer(ui.painter(), dr.center(), vr, &self.player.spectrum_bars(), halo, now_s * 0.9);
                    } else if vis == "bars" || vis == "wave" || vis == "mirror" || vis == "pulse" {
                        let (sv, _) = ui.allocate_exact_size(Vec2::new(col_w * 0.85, 38.0), Sense::hover());
                        paint_strip_visualizer(ui.painter(), sv, vis, &self.player.spectrum_bars(), &self.player.waveform_samples(), halo);
                    }
                }
                ui.add_space(10.0);
                ui.set_max_width(col_w);
                ui.add(egui::Label::new(RichText::new(&ct.title).strong().size(22.5).color(pal.text_primary)).wrap());
                if ui.add(egui::Label::new(RichText::new(&ct.artist).size(15.0).color(pal.text_secondary)).truncate().sense(Sense::click())).clicked() {
                    let a = ct.artist.clone();
                    self.expanded_player = false;
                    self.open_artist(&a, ctx);
                }
                self.draw_track_status_chips(ui, snap, pal, ct, now_s as f64, false);
                ui.add_space(8.0);
                // Quick track action strip (Like, Add to Playlist, Download, Radio, More — matching NowPlayingScreen.tsx)
                let is_fav = snap.favorites.iter().any(|id| id == &ct.id);
                let is_dl = snap.downloads.iter().any(|id| id == &ct.id);
                let btn_count = if ct.youtube_id.is_some() { 5.0 } else { 4.0 };
                let strip_w = btn_count * 38.0 + (btn_count - 1.0) * 8.0;
                let lead_a = ((col_w - strip_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(lead_a);
                    if icon_btn(
                        ui,
                        "exp_like",
                        Icon::Heart { filled: is_fav },
                        34.0,
                        18.0,
                        if is_fav { pal.highlight } else { pal.text_secondary },
                        pal.card,
                    )
                    .on_hover_text(if is_fav { "Remove from Favorites" } else { "Add to Favorites" })
                    .clicked()
                    {
                        self.player.toggle_favorite(ct);
                    }
                    ui.add_space(6.0);
                    if icon_btn(ui, "exp_add_pl", Icon::ListPlus, 34.0, 18.0, pal.text_secondary, pal.card)
                        .on_hover_text("Add to playlist")
                        .clicked()
                    {
                        self.playlist_picker_track = Some(ct.clone());
                    }
                    ui.add_space(6.0);
                    if icon_btn(
                        ui,
                        "exp_dl",
                        if is_dl { Icon::Check } else { Icon::Download },
                        34.0,
                        18.0,
                        if is_dl { pal.highlight } else { pal.text_secondary },
                        pal.card,
                    )
                    .on_hover_text(if is_dl { "Remove download" } else { "Download offline" })
                    .clicked()
                    {
                        if is_dl {
                            self.player.remove_download(&ct.id);
                        } else {
                            self.player.download_track(ct.clone());
                        }
                    }
                    if ct.youtube_id.is_some() {
                        ui.add_space(6.0);
                        if icon_btn(ui, "exp_radio", Icon::Radio, 34.0, 18.0, pal.text_secondary, pal.card)
                            .on_hover_text("Start song radio")
                            .clicked()
                        {
                            self.player.start_radio(ct.clone());
                            self.show_toast("Started song radio", now_s as f64);
                        }
                    }
                    ui.add_space(6.0);
                    if icon_btn(ui, "exp_more", Icon::MoreVertical, 34.0, 18.0, pal.text_secondary, pal.card)
                        .on_hover_text("More options")
                        .clicked()
                    {
                        self.options_track = Some((ct.clone(), None));
                    }
                });
                if self.expanded_right_tab != ExpandedRightTab::Queue {
                    ui.add_space(8.0);
                    let peek_w = (col_w * 0.86).min(360.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(peek_w, 30.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            self.draw_next_up_peek(ui, pal);
                        },
                    );
                }
            });
            ui.add_space(20.0);
            ui.allocate_ui_with_layout(Vec2::new(col_w, body_h), Layout::top_down(Align::LEFT), |ui| {
                self.draw_lyrics_panel(ui, ctx, snap, pal, ct, now_s as f64, true);
            });
        });

        ui.add_space(8.0);
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(48, 0)).show(ui, |ui| {
            self.draw_seek_and_transport(ui, snap, pal, ct.id.as_str(), true);
            if !snap.current_bookmarks.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Markers:").size(11.0).strong().color(pal.text_secondary));
                    for bm in &snap.current_bookmarks {
                        let resp = pill_btn(ui, &format!("{} ×", bm.label), false, pal)
                            .on_hover_text("Click to jump; right-click to remove bookmark");
                        if resp.clicked() {
                            self.player.seek_to(bm.time_sec);
                        } else if resp.secondary_clicked() {
                            self.player.remove_track_bookmark(&ct.id, bm.time_sec);
                        }
                    }
                });
            }
            ui.add_space(4.0);
            // Volume bar in Expanded Player (matching NowPlayingScreen.tsx)
            let vol_group_w = 240.0_f32;
            let lead_v = ((ui.available_width() - vol_group_w) * 0.5).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(lead_v);
                let mut vol = snap.volume;
                let mute_r = icon_btn(ui, "exp_mute", Icon::Volume { muted: vol <= 0.01 }, 24.0, 15.0, pal.text_secondary, pal.card)
                    .on_hover_text("Mute (M)");
                if mute_r.clicked() {
                    self.player.set_volume(if vol <= 0.01 { 0.8 } else { 0.0 });
                }
                let slider_r = ui.add_sized(Vec2::new(158.0, 16.0), egui::Slider::new(&mut vol, 0.0..=1.0).show_value(false));
                if slider_r.changed() {
                    self.player.set_volume(vol);
                }
                if mute_r.hovered() || slider_r.hovered() {
                    let sy = ctx.input(|i| i.smooth_scroll_delta.y);
                    if sy.abs() > 1.0 {
                        let d = if sy > 0.0 { 0.04 } else { -0.04 };
                        self.player.set_volume((snap.volume + d).clamp(0.0, 1.0));
                    }
                }
                ui.label(
                    RichText::new(format!("{:.0}%", snap.volume * 100.0))
                        .monospace()
                        .size(11.0)
                        .color(pal.text_secondary),
                );
            });
        });
    }

    fn draw_bottom_mini_bar(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        cover_tex: Option<&CoverArt>,
        art_pal: Option<ArtPalette>,
        now_s: f32,
    ) {
        let Some(ref ct) = snap.current_track else {
            return;
        };
        let bar_rect = ui.max_rect();
        if snap.settings.album_art_colors.unwrap_or(true) {
            if let Some(ap) = art_pal {
                // Matches MiniPlayer.tsx:52 linear-gradient(to right, artColors.dark, var(--bg-primary))
                paint_horizontal_gradient(ui.painter(), bar_rect, pal.art_tint(ap.dark, ap.rgb), pal.primary);
            }
        }
        let (live_t, live_d) = self.player.live_timing(snap.duration);
        let pct = if live_d > 0.0 { (live_t / live_d).clamp(0.0, 1.0) as f32 } else { 0.0 };
        ui.painter().rect_filled(Rect::from_min_size(bar_rect.left_top(), Vec2::new(bar_rect.width(), 2.5)), CornerRadius::ZERO, pal.card);
        ui.painter().rect_filled(Rect::from_min_size(bar_rect.left_top(), Vec2::new(bar_rect.width() * pct, 2.5)), CornerRadius::ZERO, pal.highlight);

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let (art_r, art_resp) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
            paint_rounded_cover(ui.painter(), art_r, 8.0, cover_tex, pal.card, pal.text_secondary);
            if art_resp.clicked() {
                self.expanded_player = true;
            }
            ui.add_space(8.0);
            let meta_w = (ui.available_width() - 160.0).max(120.0);
            ui.allocate_ui_with_layout(Vec2::new(meta_w, 44.0), Layout::top_down(Align::LEFT), |ui| {
                ui.set_max_width(meta_w);
                ui.horizontal(|ui| {
                    if ui.add(egui::Label::new(RichText::new(&ct.title).strong().size(14.5).color(pal.text_primary)).truncate().sense(Sense::click())).clicked() {
                        self.expanded_player = true;
                    }
                    if snap.is_playing {
                        let (eq_r, _) = ui.allocate_exact_size(Vec2::new(18.0, 14.0), Sense::hover());
                        paint_eq_bars(ui.painter(), eq_r.center(), pal.highlight, now_s);
                    }
                });
                ui.add(egui::Label::new(RichText::new(&ct.artist).size(12.0).color(pal.text_secondary)).truncate());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                if icon_btn(ui, "bot_open_panel", Icon::PanelRightOpen, 32.0, 18.0, pal.text_secondary, pal.card).on_hover_text("Show player panel").clicked() {
                    self.show_right_panel = true;
                    self.persist_pc_layout();
                }
                let cast_col = if snap.active_cast_name.is_some() { pal.highlight } else { pal.text_secondary };
                if icon_btn(ui, "bot_cast", Icon::Cast, 30.0, 16.0, cast_col, pal.card).on_hover_text("Play on TV / UPnP speaker").clicked() {
                    self.open_cast_modal();
                }
                if icon_btn(ui, "bot_next", Icon::SkipForward, 32.0, 18.0, pal.text_primary, pal.card).clicked() {
                    self.player.next_track();
                }
                let pp = if snap.is_playing { Icon::Pause } else { Icon::Play };
                if icon_btn(ui, "bot_pp", pp, 34.0, 20.0, pal.text_primary, pal.card).clicked() {
                    self.player.toggle_play();
                }
            });
        });
    }
}

impl LyricsState {
    pub(crate) fn clone_or_extract(&self) -> LyricsSnapshot {
        LyricsSnapshot {
            loading: self.loading,
            lines: self.lines.clone(),
        }
    }
}

pub(crate) struct LyricsSnapshot {
    pub(crate) loading: bool,
    pub(crate) lines: Vec<LyricLine>,
}

/// A few songs from each artist, taken in turns so no one artist fills the first page.
pub(crate) async fn picks_for_artists(youtube: &std::sync::Arc<crate::yt_native::YouTubeEngine>, names: &[String]) -> Vec<Track> {
    let mut lists = Vec::new();
    for name in names.iter().take(8) {
        let songs: Vec<Track> = youtube
            .search_songs(name)
            .await
            .into_iter()
            .filter(|t| t.duration > 30.0 && t.duration <= 600.0)
            .take(8)
            .collect();
        lists.push(songs);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for round in 0..8 {
        for list in &lists {
            if let Some(t) = list.get(round) {
                if seen.insert(t.id.clone()) {
                    out.push(t.clone());
                }
            }
        }
    }
    out
}

/// The window's title bar in theme colours: drag, double-click to maximise,
/// minimise / maximise / close, and resizing from the window edges.
fn draw_title_bar(root_ui: &mut Ui, pal: &ThemePalette) {
    let ctx = root_ui.ctx().clone();
    let (maximized, title) = ctx.input(|i| {
        let v = i.viewport();
        (v.maximized.unwrap_or(false), v.title.clone())
    });
    egui::Panel::top("frf_title_bar")
        .exact_size(32.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::NONE.fill(pal.surface))
        .show_inside(root_ui, |ui| {
            let bar = ui.max_rect();
            let drag = ui.interact(bar, Id::new("title_drag"), Sense::click_and_drag());
            if drag.double_clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            let text_clip = Rect::from_min_max(bar.min, Pos2::new(bar.right() - 150.0, bar.bottom()));
            ui.painter().with_clip_rect(text_clip).text(
                Pos2::new(bar.left() + 14.0, bar.center().y),
                egui::Align2::LEFT_CENTER,
                title.as_deref().unwrap_or("FRF Music"),
                egui::FontId::proportional(12.5),
                pal.text_secondary,
            );
            // Right to left: close, maximise, minimise.
            for slot in 0..3 {
                let r = Rect::from_min_size(
                    Pos2::new(bar.right() - 46.0 * (slot as f32 + 1.0), bar.top()),
                    Vec2::new(46.0, bar.height()),
                );
                let tip = ["Close", if maximized { "Restore" } else { "Maximize" }, "Minimize"][slot];
                let resp = ui.interact(r, Id::new(("title_btn", slot)), Sense::click()).on_hover_text(tip);
                let mut col = pal.text_primary;
                if resp.hovered() {
                    let fill = if slot == 0 { Color32::from_rgb(232, 17, 35) } else { pal.shade(pal.surface, 0.12) };
                    ui.painter().rect_filled(r, CornerRadius::ZERO, fill);
                    if slot == 0 {
                        col = Color32::WHITE;
                    }
                }
                let (p, c, st) = (ui.painter(), r.center(), Stroke::new(1.2_f32, col));
                match slot {
                    0 => {
                        p.line_segment([c + Vec2::new(-4.5, -4.5), c + Vec2::new(4.5, 4.5)], st);
                        p.line_segment([c + Vec2::new(-4.5, 4.5), c + Vec2::new(4.5, -4.5)], st);
                    }
                    1 => {
                        let sq = Rect::from_center_size(c, Vec2::splat(9.0));
                        p.rect_stroke(sq, CornerRadius::ZERO, st, egui::StrokeKind::Inside);
                        if maximized {
                            let t = Vec2::new(2.5, -2.5);
                            p.line_segment([sq.left_top() + t, sq.right_top() + t], st);
                            p.line_segment([sq.right_top() + t, sq.right_bottom() + t], st);
                        }
                    }
                    _ => {
                        p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], st);
                    }
                }
                if resp.clicked() {
                    match slot {
                        0 => crate::sw_host::CLOSE_CLICKED.store(true, Ordering::Relaxed),
                        1 => ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
                        _ => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                    }
                }
            }
        });

    if maximized {
        return;
    }
    // A window without the system frame has no resize borders of its own.
    let screen = ctx.content_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let m = 5.0;
    let (w, e) = (pos.x <= screen.left() + m, pos.x >= screen.right() - m);
    let (n, s) = (pos.y <= screen.top() + m, pos.y >= screen.bottom() - m);
    use egui::viewport::ResizeDirection as Dir;
    let (dir, cursor) = match (n, s, w, e) {
        (true, _, true, _) => (Dir::NorthWest, egui::CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (Dir::NorthEast, egui::CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (Dir::SouthWest, egui::CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (Dir::SouthEast, egui::CursorIcon::ResizeSouthEast),
        (true, ..) => (Dir::North, egui::CursorIcon::ResizeNorth),
        (_, true, ..) => (Dir::South, egui::CursorIcon::ResizeSouth),
        (_, _, true, _) => (Dir::West, egui::CursorIcon::ResizeWest),
        (_, _, _, true) => (Dir::East, egui::CursorIcon::ResizeEast),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

/// A miniature of the app (sidebar, covers, player) drawn in one theme's colours.
fn theme_preview_card(ui: &mut Ui, th: &ThemePalette, width: f32, selected: bool, pal: &ThemePalette) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 144.0), Sense::click());
    if !ui.is_rect_visible(r) {
        return resp;
    }
    let p = ui.painter();
    let view = Rect::from_min_size(r.min, Vec2::new(width, 112.0));
    let bar = |x: f32, y: f32, w: f32, h: f32, c: Color32| {
        p.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)), CornerRadius::same(3), c);
    };
    p.rect_filled(view, CornerRadius::same(10), th.primary);
    // Sidebar
    let side_w = width * 0.24;
    bar(view.left() + 4.0, view.top() + 4.0, side_w, 82.0, th.surface);
    for i in 0..4 {
        let c = if i == 0 { th.highlight } else { with_alpha(th.text_secondary, 150) };
        bar(view.left() + 10.0, view.top() + 14.0 + i as f32 * 13.0, side_w - 14.0, 5.0, c);
    }
    // Heading and three covers
    let x = view.left() + side_w + 12.0;
    let w = view.right() - x - 8.0;
    bar(x, view.top() + 10.0, w * 0.5, 7.0, th.text_primary);
    let tile = (w - 12.0) / 3.0;
    for i in 0..3 {
        let tx = x + i as f32 * (tile + 6.0);
        bar(tx, view.top() + 25.0, tile, 38.0, th.card);
        bar(tx, view.top() + 68.0, tile * 0.8, 4.0, th.text_primary);
        bar(tx, view.top() + 76.0, tile * 0.5, 4.0, th.text_secondary);
    }
    // Player bar
    let py = view.bottom() - 22.0;
    bar(view.left() + 4.0, py, width - 8.0, 18.0, th.surface);
    p.circle_filled(Pos2::new(view.left() + 16.0, py + 9.0), 6.0, th.highlight);
    bar(view.left() + 30.0, py + 7.5, width - 44.0, 3.0, th.border);
    bar(view.left() + 30.0, py + 7.5, (width - 44.0) * 0.4, 3.0, th.highlight);

    let edge = if selected {
        Stroke::new(2.5_f32, pal.highlight)
    } else if resp.hovered() {
        Stroke::new(1.5_f32, th.highlight)
    } else {
        Stroke::new(1.0_f32, th.border)
    };
    p.rect_stroke(view, CornerRadius::same(10), edge, egui::StrokeKind::Inside);
    p.text(Pos2::new(r.left() + 4.0, r.bottom() - 16.0), egui::Align2::LEFT_CENTER, th.label, egui::FontId::proportional(13.5), pal.text_primary);
    if selected {
        icons::paint(p, Icon::Check, Pos2::new(r.right() - 10.0, r.bottom() - 16.0), 15.0, pal.highlight);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Text for a fixed-size box: wraps up to `rows` lines, then ends with "…".
fn elided_galley(painter: &egui::Painter, text: String, size: f32, color: Color32, width: f32, rows: usize) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text, egui::FontId::proportional(size), color, width);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    painter.layout_job(job)
}

#[derive(Clone, Debug)]
struct HomeArtistItem {
    name: String,
    subtitle: String,
    photo_url: Option<String>,
    browse_id: Option<String>,
}

fn home_card_dims(compact: bool, large: bool) -> (f32, f32) {
    if compact {
        (132.0, 12.0)
    } else if large {
        (184.0, 16.0)
    } else {
        (156.0, 14.0)
    }
}

fn draw_home_shelf_header(
    ui: &mut Ui,
    strip_id: &str,
    subtitle: &str,
    title: &str,
    show_arrows: bool,
    action_label: Option<&str>,
    pal: &ThemePalette,
) -> (f32, bool) {
    let mut delta_x = 0.0;
    let mut action_clicked = false;
    if !subtitle.is_empty() {
        ui.label(
            RichText::new(subtitle.to_ascii_uppercase())
                .size(11.0)
                .strong()
                .color(pal.text_secondary),
        );
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong().size(21.5).color(pal.text_primary));
        if show_arrows || action_label.is_some() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if show_arrows {
                    if icon_btn(ui, ("sh_r", strip_id), Icon::ChevronRight, 28.0, 14.0, pal.text_primary, pal.card).clicked() {
                        delta_x += 340.0;
                    }
                    if icon_btn(ui, ("sh_l", strip_id), Icon::ChevronLeft, 28.0, 14.0, pal.text_primary, pal.card).clicked() {
                        delta_x -= 340.0;
                    }
                }
                if let Some(lbl) = action_label {
                    if show_arrows {
                        ui.add_space(6.0);
                    }
                    if pill_btn(ui, lbl, false, pal).clicked() {
                        action_clicked = true;
                    }
                }
            });
        }
    });
    (delta_x, action_clicked)
}

fn primary_artist_name(raw: &str) -> Option<String> {
    let cleaned = raw
        .split(',')
        .next()
        .unwrap_or("")
        .split(" feat.")
        .next()
        .unwrap_or("")
        .split(" ft.")
        .next()
        .unwrap_or("")
        .split(" featuring ")
        .next()
        .unwrap_or("")
        .trim();
    if cleaned.is_empty() {
        return None;
    }
    let low = cleaned.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "unknown artist" | "youtube artist" | "youtube music" | "youtube" | "various artists"
    ) {
        return None;
    }
    Some(cleaned.to_string())
}

fn build_home_artists(
    snap: &UiSnapshot,
    quick_picks: &[Track],
    feed: &[HomeShelfRow],
    recent_items: &[RecentSearchItem],
) -> Vec<HomeArtistItem> {
    let mut out: Vec<HomeArtistItem> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let cap = 14;

    // 1) Followed artists first
    for fa in &snap.followed_artists {
        if out.len() >= cap {
            return out;
        }
        let name = fa.name.trim();
        if name.is_empty() {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let fallback_photo = fa.photo.clone().or_else(|| {
            snap.track_store
                .values()
                .find(|t| t.artist.to_ascii_lowercase().contains(&name.to_ascii_lowercase()))
                .and_then(|t| t.cover_url.clone())
        });
        out.push(HomeArtistItem {
            name: name.to_string(),
            subtitle: "Followed".to_string(),
            photo_url: fallback_photo,
            browse_id: None,
        });
    }

    // 2) Recently searched artists (keeps artist photo if already seen)
    for item in recent_items {
        if out.len() >= cap {
            return out;
        }
        if item.kind != "artist" {
            continue;
        }
        let Some(raw_name) = item.artist_name.as_deref() else {
            continue;
        };
        let Some(name) = primary_artist_name(raw_name) else {
            continue;
        };
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        out.push(HomeArtistItem {
            name,
            subtitle: "Recent".to_string(),
            photo_url: item.thumbnail.clone(),
            browse_id: None,
        });
    }

    // 3) Most played artists from listening history
    let mut play_totals: HashMap<String, (String, u32, Option<String>)> = HashMap::new();
    for (id, &cnt) in &snap.play_counts {
        if cnt == 0 {
            continue;
        }
        let Some(t) = snap.track_store.get(id) else {
            continue;
        };
        let Some(name) = primary_artist_name(&t.artist) else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        let entry = play_totals
            .entry(key)
            .or_insert_with(|| (name, 0, t.cover_url.clone()));
        entry.1 += cnt;
        if entry.2.is_none() {
            entry.2 = t.cover_url.clone();
        }
    }
    let mut sorted_plays: Vec<(String, u32, Option<String>)> = play_totals.into_values().collect();
    sorted_plays.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (name, cnt, photo) in sorted_plays {
        if out.len() >= cap {
            return out;
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let sub = if cnt == 1 {
            "1 play".to_string()
        } else {
            format!("{cnt} plays")
        };
        out.push(HomeArtistItem {
            name,
            subtitle: sub,
            photo_url: photo,
            browse_id: None,
        });
    }

    // 4) Recently played & Quick Picks & Home Feed artists so Home always shows artists
    for t in snap.recently_played.iter() {
        if out.len() >= cap {
            return out;
        }
        let Some(name) = primary_artist_name(&t.artist) else {
            continue;
        };
        if seen.insert(name.to_ascii_lowercase()) {
            out.push(HomeArtistItem {
                name,
                subtitle: "Recent".to_string(),
                photo_url: t.cover_url.clone(),
                browse_id: None,
            });
        }
    }
    for t in quick_picks
        .iter()
        .chain(feed.iter().flat_map(|row| row.tracks.iter()))
    {
        if out.len() >= cap {
            return out;
        }
        let Some(name) = primary_artist_name(&t.artist) else {
            continue;
        };
        if seen.insert(name.to_ascii_lowercase()) {
            out.push(HomeArtistItem {
                name,
                subtitle: "For you".to_string(),
                photo_url: t.cover_url.clone(),
                browse_id: None,
            });
        }
    }

    out
}

#[derive(Debug, PartialEq, Eq)]
enum SearchUrlAction {
    ShareLink(String),
    SpotifyPlaylist(String),
    SpotifyTrack(String),
    YouTubePlaylist(String),
    YouTubeVideo(String),
}

fn extract_youtube_video_id_from_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let after_host = if let Some(pos) = lower.find("youtu.be/") {
        &trimmed[pos + "youtu.be/".len()..]
    } else if lower.contains("youtube.com/") {
        if let Some(pos) = lower.find("/shorts/") {
            &trimmed[pos + "/shorts/".len()..]
        } else if let Some(qpos) = trimmed.find('?') {
            for part in trimmed[qpos + 1..].split('&') {
                if let Some(v) = part.strip_prefix("v=") {
                    let id: String = v.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
                    if id.len() == 11 {
                        return Some(id);
                    }
                }
            }
            return None;
        } else {
            return None;
        }
    } else {
        return None;
    };
    let id: String = after_host
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (id.len() == 11).then_some(id)
}

fn detect_search_url(raw: &str) -> Option<SearchUrlAction> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if s.starts_with("FRFPL1:")
        || s.starts_with("FRFSG1:")
        || low.starts_with("frfmusic://")
        || low.contains("frf-music/share")
    {
        return Some(SearchUrlAction::ShareLink(s.to_string()));
    }
    if low.contains("open.spotify.com/playlist/") || low.starts_with("spotify:playlist:") {
        return Some(SearchUrlAction::SpotifyPlaylist(s.to_string()));
    }
    if low.contains("open.spotify.com/track/") || low.starts_with("spotify:track:") {
        return Some(SearchUrlAction::SpotifyTrack(s.to_string()));
    }
    if low.contains("youtube.com/playlist") || (low.contains("youtube.com/") && low.contains("list=") && !low.contains("v=")) {
        let pl = crate::yt_native::extract_playlist_id(s);
        if !pl.is_empty() {
            return Some(SearchUrlAction::YouTubePlaylist(pl));
        }
    }
    if let Some(vid) = extract_youtube_video_id_from_url(s) {
        return Some(SearchUrlAction::YouTubeVideo(vid));
    }
    None
}

fn bounded_edit_distance(a: &str, b: &str, max_dist: usize) -> Option<usize> {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.len().abs_diff(bc.len()) > max_dist {
        return None;
    }
    let mut prev: Vec<usize> = (0..=bc.len()).collect();
    let mut curr = vec![0usize; bc.len() + 1];
    for (i, &ca) in ac.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &cb) in bc.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
            if curr[j + 1] < row_min {
                row_min = curr[j + 1];
            }
        }
        if row_min > max_dist {
            return None;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    (prev[bc.len()] <= max_dist).then_some(prev[bc.len()])
}

/// Multi-word, order-independent, bounded typo-tolerant matcher for local library search.
fn fuzzy_lib_match_score(query_low: &str, fields: &[&str]) -> Option<i32> {
    let q = query_low.trim().to_ascii_lowercase();
    if q.is_empty() {
        return None;
    }
    let q_tokens: Vec<&str> = q
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if q_tokens.is_empty() {
        return None;
    }

    let fields_low: Vec<String> = fields.iter().map(|f| f.to_ascii_lowercase()).collect();
    let mut score: i32 = 0;
    if let Some(first) = fields_low.first() {
        if *first == q {
            score += 120;
        } else if first.starts_with(&q) {
            score += 75;
        } else if first.contains(&q) {
            score += 45;
        }
    }
    if fields_low.iter().skip(1).any(|f| f.contains(&q)) {
        score += 30;
    }

    let mut word_buf: Vec<&str> = Vec::new();
    for f in &fields_low {
        word_buf.extend(
            f.split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| !w.is_empty()),
        );
    }

    let mut matched = 0usize;
    for tok in &q_tokens {
        if fields_low.iter().any(|f| f.contains(tok)) {
            matched += 1;
            score += 22;
            continue;
        }
        let max_dist = if tok.len() >= 7 {
            2
        } else if tok.len() >= 4 {
            1
        } else {
            0
        };
        if max_dist > 0 {
            if let Some(dist) = word_buf
                .iter()
                .filter_map(|w| bounded_edit_distance(tok, w, max_dist))
                .min()
            {
                matched += 1;
                score += if dist == 1 { 12 } else { 7 };
            }
        }
    }

    if matched == q_tokens.len() {
        Some(score + 20)
    } else {
        None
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
            album: "A".into(),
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
    fn coll_sort_cycles_and_orders_tracks() {
        let base = vec![
            mk_track("1", "Zebra", "Beta", 210.0),
            mk_track("2", "Alpha", "Charlie", 120.0),
            mk_track("3", "Middle", "Alpha", 300.0),
        ];

        let mut az = base.clone();
        CollSort::TitleAZ.apply(&mut az);
        assert_eq!(az.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["2", "3", "1"]);

        let mut artist = base.clone();
        CollSort::ArtistAZ.apply(&mut artist);
        assert_eq!(artist.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["3", "1", "2"]);

        let mut short = base.clone();
        CollSort::Shortest.apply(&mut short);
        assert_eq!(short.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["2", "1", "3"]);

        let mut long = base.clone();
        CollSort::Longest.apply(&mut long);
        assert_eq!(long.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["3", "1", "2"]);

        let mut cur = CollSort::Default;
        for _ in 0..5 {
            cur = cur.next();
        }
        assert_eq!(cur, CollSort::Default);
    }

    #[test]
    fn logo_mask_separates_note_from_background() {
        let img = build_logo_mask_image(crate::APP_ICON_PNG).expect("embedded icon loads");
        assert_eq!(img.size, [128, 128]);
        let transparent_bg = img.pixels.iter().filter(|c| c.a() == 0).count();
        let opaque_note = img.pixels.iter().filter(|c| c.a() == 255).count();
        assert!(transparent_bg > 14_000, "expected black square background to be transparent, got {transparent_bg}");
        assert!(opaque_note > 800, "expected white note glyph to be opaque, got {opaque_note}");
        assert!(img.pixels.iter().filter(|c| c.a() > 0).all(|c| {
            c.r().abs_diff(c.a()) <= 1 && c.g().abs_diff(c.a()) <= 1 && c.b().abs_diff(c.a()) <= 1
        }));
    }

    #[test]
    fn extract_history_youtube_id_handles_yt_dash_and_underscore() {
        assert_eq!(
            extract_history_youtube_id("yt-dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_history_youtube_id("yt_dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_history_youtube_id("dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(extract_history_youtube_id("local-1700000001"), None);
    }

    #[test]
    fn detect_search_url_routes_share_spotify_and_youtube_links() {
        assert!(matches!(
            detect_search_url("FRFSG1:abc"),
            Some(SearchUrlAction::ShareLink(_))
        ));
        assert!(matches!(
            detect_search_url("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=xyz"),
            Some(SearchUrlAction::SpotifyPlaylist(_))
        ));
        assert!(matches!(
            detect_search_url("https://open.spotify.com/track/11dFghVXANMlKmJXsNCbNl"),
            Some(SearchUrlAction::SpotifyTrack(_))
        ));
        assert_eq!(
            detect_search_url("https://youtu.be/dQw4w9WgXcQ?t=10"),
            Some(SearchUrlAction::YouTubeVideo("dQw4w9WgXcQ".into()))
        );
        assert_eq!(
            detect_search_url("https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RDAMVM"),
            Some(SearchUrlAction::YouTubeVideo("dQw4w9WgXcQ".into()))
        );
        assert!(matches!(
            detect_search_url("https://music.youtube.com/playlist?list=PL123456"),
            Some(SearchUrlAction::YouTubePlaylist(_))
        ));
        assert_eq!(detect_search_url("kendrick lamar humbl"), None);
    }

    #[test]
    fn fuzzy_lib_match_handles_multi_word_and_typos() {
        let exact = fuzzy_lib_match_score("humble", &["HUMBLE.", "Kendrick Lamar", "DAMN."]);
        let typo = fuzzy_lib_match_score("kenderick humbl", &["HUMBLE.", "Kendrick Lamar", "DAMN."]);
        let reordered = fuzzy_lib_match_score("rocky doja", &["Doja", "$NOT, A$AP Rocky", ""]);
        let unrelated = fuzzy_lib_match_score("taylor swift", &["Doja", "$NOT, A$AP Rocky", ""]);
        assert!(exact.is_some());
        assert!(typo.is_some());
        assert!(reordered.is_some());
        assert!(unrelated.is_none());
        assert!(exact.unwrap() > typo.unwrap());
    }

    #[test]
    fn primary_artist_name_splits_features_and_skips_placeholders() {
        assert_eq!(
            primary_artist_name("$NOT, A$AP Rocky").as_deref(),
            Some("$NOT")
        );
        assert_eq!(
            primary_artist_name("Drake feat. 21 Savage").as_deref(),
            Some("Drake")
        );
        assert_eq!(
            primary_artist_name("Hall & Oates").as_deref(),
            Some("Hall & Oates")
        );
        assert_eq!(primary_artist_name("Unknown Artist"), None);
        assert_eq!(primary_artist_name("YouTube Music"), None);
    }

    #[test]
    fn home_card_dims_stay_balanced_across_density_tiers() {
        let (c_sz, c_gap) = home_card_dims(true, false);
        let (n_sz, n_gap) = home_card_dims(false, false);
        let (l_sz, l_gap) = home_card_dims(false, true);
        assert!(c_sz < n_sz && n_sz < l_sz);
        assert!(c_gap <= n_gap && n_gap <= l_gap);
    }
}
