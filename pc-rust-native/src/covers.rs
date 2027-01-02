use crate::icons::{self, Icon};
use crate::theme::with_alpha;
use egui::{
    self, Color32, ColorImage, CornerRadius, Mesh, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

static CACHE_EPOCH_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn cache_now_ms() -> u64 {
    CACHE_EPOCH_START
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis() as u64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtPalette {
    /// Raw dominant cover colour (matches `artColors.rgb` in `src/utils/artColors.ts`).
    pub rgb: Color32,
    /// Strong accent derived from dominant hue, readable on dark UI (`artColors.accent`).
    pub accent: Color32,
    /// Deep tinted background shade preserving exact hue (`artColors.dark`).
    pub dark: Color32,
}

#[derive(Clone)]
pub struct CoverArt {
    /// Crisp pre-filtered ~112px short-side mip for rows/sidebar/queue (zero bilinear downscale aliasing).
    pub small: TextureHandle,
    /// Crisp ~280-300px short-side mip for Home/Library/Mix/Video cards.
    pub medium: TextureHandle,
    /// Full HD ~544px short-side (or <=1280px via `get_hd`) for player vinyl, expanded view & wallpapers.
    pub large: Option<TextureHandle>,
}

impl CoverArt {
    /// Wraps a single pre-sized texture handle (e.g. a Lanczos3-sized modal preview).
    pub fn from_handle(tex: TextureHandle) -> Self {
        Self {
            small: tex.clone(),
            medium: tex.clone(),
            large: Some(tex),
        }
    }

    /// Automatically selects the pre-filtered mip level matched to the physical draw size
    /// (`logical_px * pixels_per_point`) so images are crisp on both small 44px rows (no shimmering)
    /// and large 340px+ / HiDPI views (no blur).
    pub fn for_extent(&self, max_phys_px: f32) -> &TextureHandle {
        if max_phys_px <= 96.0 {
            &self.small
        } else if max_phys_px <= 264.0 {
            &self.medium
        } else {
            self.large.as_ref().unwrap_or(&self.medium)
        }
    }
}

enum CoverState {
    Loading,
    Ready {
        art: CoverArt,
        palette: ArtPalette,
        last_seen_ms: AtomicU64,
    },
    Failed,
}

struct MipRgba {
    rgba: Vec<u8>,
    width: usize,
    height: usize,
}

struct PendingImage {
    cache_key: String,
    small: Option<MipRgba>,
    medium: Option<MipRgba>,
    large: Option<MipRgba>,
    palette: ArtPalette,
}

// Lean texture budgets: 128 covers keep visible shelves 100% hot with zero LRU thrash,
// Keep in-RAM texture cache compact (~8-10 MiB steady state for software rendering)
// while giving ample headroom so visible covers never thrash; off-screen covers reload in ~1-2ms from SSD.
// A phone shows fewer covers at once and has less memory to spare.
const MAX_COVER_TEXTURES: usize = if cfg!(target_os = "android") { 36 } else { 64 };
const MAX_LARGE_TEXTURES: usize = if cfg!(target_os = "android") { 2 } else { 3 }; // active Now Playing art + wallpaper + artist/hero banner
const MAX_DISK_CACHE_FILES: usize = 350;
const MAX_DISK_CACHE_BYTES: u64 = 10 * 1024 * 1024; // 10 MiB SSD cover cache budget

const MAX_GIF_DIM: u32 = 480;
const MAX_GIF_FRAMES: usize = 40;
const MAX_GIF_TOTAL_BYTES: usize = 10 * 1024 * 1024; // 10 MiB decoded frame cap
const MIN_GIF_DELAY_MS: u64 = 20;
const MAX_GIF_DELAY_MS: u64 = 2000;
const DEFAULT_GIF_DELAY_MS: u64 = 100;
const MAX_ANIMATED_GIFS: usize = 1;

struct DecodedGifFrame {
    mip: MipRgba,
    delay_ms: u64,
}

enum DecodedBackground {
    Animated(Vec<DecodedGifFrame>),
    Static(MipRgba),
}

struct PendingAnimatedBg {
    key: String,
    result: Option<DecodedBackground>,
}

struct AnimatedGifData {
    frames: Vec<MipRgba>,
    delays_ms: Vec<u64>,
    texture: TextureHandle,
    uploaded_frame: usize,
    started_at: Instant,
}

enum AnimatedBgState {
    Loading,
    Animated(AnimatedGifData),
    Static(TextureHandle),
    Failed,
}

pub struct CoverCache {
    client: reqwest::Client,
    runtime: tokio::runtime::Handle,
    disk_dir: Option<std::path::PathBuf>,
    entries: Mutex<HashMap<String, CoverState>>,
    lru: Mutex<VecDeque<String>>,
    large_lru: Mutex<VecDeque<String>>,
    completed: Mutex<Vec<PendingImage>>,
    inflight: Mutex<HashSet<String>>,
    animated_gifs: Mutex<HashMap<String, AnimatedBgState>>,
    animated_lru: Mutex<VecDeque<String>>,
    animated_completed: Mutex<Vec<PendingAnimatedBg>>,
    animated_inflight: Mutex<HashSet<String>>,
    http_sem: Arc<Semaphore>,
    decode_sem: Arc<Semaphore>,
}

impl CoverCache {
    #[allow(dead_code)]
    pub fn new(client: reqwest::Client, runtime: tokio::runtime::Handle) -> Arc<Self> {
        Self::new_with_dir(client, runtime, None)
    }

    pub fn new_with_dir(
        client: reqwest::Client,
        runtime: tokio::runtime::Handle,
        disk_dir: Option<std::path::PathBuf>,
    ) -> Arc<Self> {
        if let Some(ref d) = disk_dir {
            let _ = std::fs::create_dir_all(d);
            let cache_sub = d.join("cache");
            let _ = std::fs::create_dir_all(&cache_sub);
            runtime.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                let _ = tokio::task::spawn_blocking(move || prune_disk_cache(&cache_sub)).await;
            });
        }
        // Keep concurrent CPU image decodes tightly bounded (<=2) to prevent burst RAM spikes
        // when Home or a large playlist first populates.
        let decode_workers = 2usize;
        Arc::new(Self {
            client,
            runtime,
            disk_dir,
            entries: Mutex::new(HashMap::new()),
            lru: Mutex::new(VecDeque::new()),
            large_lru: Mutex::new(VecDeque::new()),
            completed: Mutex::new(Vec::new()),
            inflight: Mutex::new(HashSet::new()),
            animated_gifs: Mutex::new(HashMap::new()),
            animated_lru: Mutex::new(VecDeque::new()),
            animated_completed: Mutex::new(Vec::new()),
            animated_inflight: Mutex::new(HashSet::new()),
            http_sem: Arc::new(Semaphore::new(4)),
            decode_sem: Arc::new(Semaphore::new(decode_workers)),
        })
    }

    pub fn flush_uploads(&self, ctx: &egui::Context) {
        self.flush_animated_uploads(ctx);
        let ready: Vec<PendingImage> = {
            let mut q = self.completed.lock().unwrap();
            if q.is_empty() {
                return;
            }
            std::mem::take(&mut *q)
        };

        let mut map = self.entries.lock().unwrap();
        let mut lru = self.lru.lock().unwrap();
        let mut large_lru = self.large_lru.lock().unwrap();
        for item in ready {
            let is_hd_only = item.cache_key.starts_with("hd:");
            let art = if is_hd_only {
                let Some(lg) = item.large else {
                    if !matches!(map.get(&item.cache_key), Some(CoverState::Ready { .. })) {
                        map.insert(item.cache_key, CoverState::Failed);
                    }
                    continue;
                };
                let lg_img = ColorImage::from_rgba_unmultiplied([lg.width, lg.height], &lg.rgba);
                let lg_tex = ctx.load_texture(format!("cover_l:{}", item.cache_key), lg_img, TextureOptions::LINEAR);
                CoverArt::from_handle(lg_tex)
            } else {
                let (Some(sm), Some(md)) = (item.small, item.medium) else {
                    if !matches!(map.get(&item.cache_key), Some(CoverState::Ready { .. })) {
                        map.insert(item.cache_key, CoverState::Failed);
                    }
                    continue;
                };
                let sm_img = ColorImage::from_rgba_unmultiplied([sm.width, sm.height], &sm.rgba);
                let small = ctx.load_texture(format!("cover_s:{}", item.cache_key), sm_img, TextureOptions::LINEAR);
                let md_img = ColorImage::from_rgba_unmultiplied([md.width, md.height], &md.rgba);
                let medium = ctx.load_texture(format!("cover_m:{}", item.cache_key), md_img, TextureOptions::LINEAR);
                let large = item.large.map(|lg| {
                    let lg_img = ColorImage::from_rgba_unmultiplied([lg.width, lg.height], &lg.rgba);
                    ctx.load_texture(format!("cover_l:{}", item.cache_key), lg_img, TextureOptions::LINEAR)
                });
                CoverArt { small, medium, large }
            };
            let has_large = art.large.is_some();

            let now = cache_now_ms();
            if !lru.iter().any(|k| k == &item.cache_key) {
                let mut scanned = 0usize;
                let max_scan = lru.len();
                while lru.len() >= MAX_COVER_TEXTURES && scanned < max_scan {
                    scanned += 1;
                    if let Some(old) = lru.pop_front() {
                        let recently_visible = matches!(
                            map.get(&old),
                            Some(CoverState::Ready { last_seen_ms, .. })
                                if now.saturating_sub(last_seen_ms.load(Ordering::Relaxed)) < 2_000
                        );
                        if recently_visible {
                            lru.push_back(old);
                        } else {
                            map.remove(&old);
                            large_lru.retain(|k| k != &old);
                        }
                    }
                }
                lru.push_back(item.cache_key.clone());
            }
            if has_large {
                large_lru.retain(|k| k != &item.cache_key);
                large_lru.push_back(item.cache_key.clone());
                let mut scanned = 0usize;
                let max_scan = large_lru.len();
                while large_lru.len() > MAX_LARGE_TEXTURES && scanned < max_scan {
                    scanned += 1;
                    if let Some(old_lg) = large_lru.pop_front() {
                        let recently_visible = matches!(
                            map.get(&old_lg),
                            Some(CoverState::Ready { last_seen_ms, .. })
                                if now.saturating_sub(last_seen_ms.load(Ordering::Relaxed)) < 2_000
                        );
                        if recently_visible {
                            large_lru.push_back(old_lg);
                        } else if old_lg.starts_with("hd:") {
                            map.remove(&old_lg);
                            lru.retain(|k| k != &old_lg);
                        } else if let Some(CoverState::Ready { art: old_art, .. }) = map.get_mut(&old_lg) {
                            old_art.large = None;
                        }
                    }
                }
            }
            map.insert(
                item.cache_key,
                CoverState::Ready {
                    art,
                    palette: item.palette,
                    last_seen_ms: AtomicU64::new(now),
                },
            );
        }
    }

    fn flush_animated_uploads(&self, ctx: &egui::Context) {
        let ready: Vec<PendingAnimatedBg> = {
            let mut q = self.animated_completed.lock().unwrap();
            if q.is_empty() {
                return;
            }
            std::mem::take(&mut *q)
        };

        let mut map = self.animated_gifs.lock().unwrap();
        let mut lru = self.animated_lru.lock().unwrap();
        for item in ready {
            let state = match item.result {
                Some(DecodedBackground::Animated(decoded_frames)) if decoded_frames.len() >= 2 => {
                    let first = &decoded_frames[0].mip;
                    let img0 = ColorImage::from_rgba_unmultiplied(
                        [first.width, first.height],
                        &first.rgba,
                    );
                    let texture = ctx.load_texture(
                        format!("bg_gif:{}", item.key),
                        img0,
                        TextureOptions::LINEAR,
                    );
                    let mut frames = Vec::with_capacity(decoded_frames.len());
                    let mut delays_ms = Vec::with_capacity(decoded_frames.len());
                    for df in decoded_frames {
                        frames.push(df.mip);
                        delays_ms.push(df.delay_ms);
                    }
                    AnimatedBgState::Animated(AnimatedGifData {
                        frames,
                        delays_ms,
                        texture,
                        uploaded_frame: 0,
                        started_at: Instant::now(),
                    })
                }
                Some(DecodedBackground::Animated(mut decoded_frames)) if !decoded_frames.is_empty() => {
                    let mip = decoded_frames.remove(0).mip;
                    let img = ColorImage::from_rgba_unmultiplied([mip.width, mip.height], &mip.rgba);
                    let texture = ctx.load_texture(
                        format!("bg_gif_static:{}", item.key),
                        img,
                        TextureOptions::LINEAR,
                    );
                    AnimatedBgState::Static(texture)
                }
                Some(DecodedBackground::Static(mip)) => {
                    let img = ColorImage::from_rgba_unmultiplied([mip.width, mip.height], &mip.rgba);
                    let texture = ctx.load_texture(
                        format!("bg_gif_static:{}", item.key),
                        img,
                        TextureOptions::LINEAR,
                    );
                    AnimatedBgState::Static(texture)
                }
                _ => AnimatedBgState::Failed,
            };

            if !matches!(state, AnimatedBgState::Failed) {
                lru.retain(|k| k != &item.key);
                while lru.len() >= MAX_ANIMATED_GIFS {
                    if let Some(old) = lru.pop_front() {
                        map.remove(&old);
                    }
                }
                lru.push_back(item.key.clone());
            }
            map.insert(item.key, state);
        }
    }

    pub fn evict(&self, url: &str) {
        let hd_key = format!("hd:{url}");
        let lg_inf = format!("lg:{url}");
        let mut map = self.entries.lock().unwrap();
        map.remove(url);
        map.remove(&hd_key);
        let mut inf = self.inflight.lock().unwrap();
        inf.remove(url);
        inf.remove(&hd_key);
        inf.remove(&lg_inf);

        self.animated_gifs.lock().unwrap().remove(url);
        self.animated_lru.lock().unwrap().retain(|k| k != url);
        self.animated_inflight.lock().unwrap().remove(url);
        self.animated_completed
            .lock()
            .unwrap()
            .retain(|p| p.key != url);
    }

    pub fn clear_cache(&self) {
        self.entries.lock().unwrap().clear();
        self.lru.lock().unwrap().clear();
        self.large_lru.lock().unwrap().clear();
        self.inflight.lock().unwrap().clear();
        self.completed.lock().unwrap().clear();
        self.animated_gifs.lock().unwrap().clear();
        self.animated_lru.lock().unwrap().clear();
        self.animated_inflight.lock().unwrap().clear();
        self.animated_completed.lock().unwrap().clear();
        if let Some(ref d) = self.disk_dir {
            let cache_sub = d.join("cache");
            self.runtime.spawn(async move {
                let _ = tokio::fs::remove_dir_all(&cache_sub).await;
                let _ = tokio::fs::create_dir_all(&cache_sub).await;
            });
        }
    }

    /// Releases all in-memory GPU textures without touching the disk cache (e.g. after EGL context reset).
    #[allow(dead_code)]
    pub fn drop_textures_for_context_reset(&self) {
        self.entries.lock().unwrap().clear();
        self.lru.lock().unwrap().clear();
        self.large_lru.lock().unwrap().clear();
        self.inflight.lock().unwrap().clear();
        self.completed.lock().unwrap().clear();
        self.animated_gifs.lock().unwrap().clear();
        self.animated_lru.lock().unwrap().clear();
        self.animated_inflight.lock().unwrap().clear();
        self.animated_completed.lock().unwrap().clear();
    }

    /// Releases off-screen & non-active HD textures when minimized or hidden to tray;
    /// evicted entries reload in ~2ms from local SSD cache when the window is restored.
    pub fn trim_for_background(&self, keep_url: Option<&str>) {
        let mut map = self.entries.lock().unwrap();
        let mut lru = self.lru.lock().unwrap();
        let mut large_lru = self.large_lru.lock().unwrap();

        // Drop all HD `large` textures except the currently playing track's cover.
        large_lru.retain(|k| {
            let keep = keep_url.is_some_and(|u| k == u);
            if !keep {
                if let Some(CoverState::Ready { art, .. }) = map.get_mut(k) {
                    art.large = None;
                }
            }
            keep
        });

        // Trim overall in-RAM texture cache down to 6 most recent items.
        while lru.len() > 6 {
            if let Some(old) = lru.pop_front() {
                if keep_url.is_some_and(|u| old == u) {
                    lru.push_back(old);
                    break;
                }
                map.remove(&old);
                large_lru.retain(|k| k != &old);
            }
        }
        map.shrink_to_fit();
        lru.shrink_to_fit();
        large_lru.shrink_to_fit();
    }

    /// Periodic gentle active-window trim: releases off-screen HD textures and trims
    /// older thumbnails while never evicting any cover rendered in the last 5 seconds.
    pub fn trim_for_active(&self, keep_urls: &[&str]) {
        let mut map = self.entries.lock().unwrap();
        let mut lru = self.lru.lock().unwrap();
        let mut large_lru = self.large_lru.lock().unwrap();
        let now = cache_now_ms();

        let is_kept = |k: &str, m: &HashMap<String, CoverState>| {
            let bare = k.strip_prefix("hd:").unwrap_or(k);
            if keep_urls.iter().any(|u| *u == k || *u == bare) {
                return true;
            }
            matches!(
                m.get(k),
                Some(CoverState::Ready { last_seen_ms, .. })
                    if now.saturating_sub(last_seen_ms.load(Ordering::Relaxed)) < 5_000
            )
        };

        large_lru.retain(|k| {
            let keep = is_kept(k, &map);
            if !keep {
                if k.starts_with("hd:") {
                    map.remove(k);
                    lru.retain(|x| x != k);
                } else if let Some(CoverState::Ready { art, .. }) = map.get_mut(k) {
                    art.large = None;
                }
            }
            keep
        });

        let mut scanned = 0usize;
        let max_scan = lru.len();
        while lru.len() > 40 && scanned < max_scan {
            scanned += 1;
            if let Some(old) = lru.pop_front() {
                if is_kept(&old, &map) {
                    lru.push_back(old);
                } else {
                    map.remove(&old);
                    large_lru.retain(|k| k != &old);
                }
            }
        }
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    /// Fast card/row fetch (`<=192px` Google / 1-RTT `hqdefault` YouTube): builds only `small` +
    /// `medium` mips for ultra-fast grid/list loading with compact RAM footprint.
    pub fn get(self: &Arc<Self>, ctx: &egui::Context, url: &str) -> Option<(CoverArt, ArtPalette)> {
        self.get_with_limit(ctx, url, url, false, 192)
    }

    /// Priority HD fetch for large foreground art (Now Playing panel, Expanded Player, Vinyl,
    /// Playlist Hero, Fullscreen Lyrics): returns existing crisp `medium` immediately on frame 0
    /// while upgrading to crisp `448px` HD in the background and keeping it pinned in `large_lru`.
    pub fn get_large(self: &Arc<Self>, ctx: &egui::Context, url: &str) -> Option<(CoverArt, ArtPalette)> {
        if url.is_empty() {
            return None;
        }
        let existing = {
            let map = self.entries.lock().unwrap();
            match map.get(url) {
                Some(CoverState::Ready { art, palette, last_seen_ms }) => {
                    last_seen_ms.store(cache_now_ms(), Ordering::Relaxed);
                    Some((art.clone(), *palette))
                }
                _ => None,
            }
        };
        if let Some((art, palette)) = existing {
            if let Ok(mut lru) = self.lru.try_lock() {
                let half = lru.len() / 2;
                if let Some(pos) = lru.iter().take(half).position(|k| k == url) {
                    if let Some(k) = lru.remove(pos) {
                        lru.push_back(k);
                    }
                }
            }
            if art.large.is_some() {
                let mut large_lru = self.large_lru.lock().unwrap();
                if large_lru.back().map(String::as_str) != Some(url) {
                    large_lru.retain(|k| k != url);
                    large_lru.push_back(url.to_string());
                }
            } else {
                // Upgrade to HD asynchronously while continuing to display `medium` cleanly.
                let lg_key = format!("lg:{url}");
                let mut inf = self.inflight.lock().unwrap();
                if inf.insert(lg_key.clone()) {
                    drop(inf);
                    self.spawn_fetch(ctx, url, url, &lg_key, true, 448);
                }
            }
            return Some((art, palette));
        }
        self.get_with_limit(ctx, url, url, true, 448)
    }

    /// Loads up to 720px crisp HD texture (for full-width Artist Hero Banners and Desktop Wallpapers).
    pub fn get_hd(self: &Arc<Self>, ctx: &egui::Context, url: &str) -> Option<(CoverArt, ArtPalette)> {
        let key = format!("hd:{url}");
        self.get_with_limit(ctx, url, &key, true, 720)
    }

    /// Loads a background wallpaper (animated `.gif` or static PNG/JPG/WebP/single-frame GIF).
    /// For multi-frame animated GIFs, advances frames using each frame's clamped delay
    /// (`20ms..=2000ms`), schedules `ctx.request_repaint_after(next_delay)`, and returns
    /// `Some((texture_id, pixel_size, Some(next_delay)))`.
    /// For static images or single-frame GIFs, falls back cleanly with `None` delay.
    pub fn get_background(
        self: &Arc<Self>,
        ctx: &egui::Context,
        path_or_url: &str,
    ) -> Option<(egui::TextureId, Vec2, Option<Duration>)> {
        let key = path_or_url.trim();
        if key.is_empty() {
            return None;
        }
        if !is_gif_path_or_url(key) {
            return self.get_hd(ctx, key).map(|(art, _)| {
                let tex = art.large.as_ref().unwrap_or(&art.medium);
                (tex.id(), tex.size_vec2(), None)
            });
        }

        self.flush_animated_uploads(ctx);

        {
            let mut map = self.animated_gifs.lock().unwrap();
            match map.get_mut(key) {
                Some(AnimatedBgState::Animated(anim)) => {
                    let elapsed_ms = anim.started_at.elapsed().as_millis() as u64;
                    let (frame_idx, next_delay_ms) =
                        gif_frame_at_elapsed(&anim.delays_ms, elapsed_ms);
                    if frame_idx < anim.frames.len() && anim.uploaded_frame != frame_idx {
                        let f = &anim.frames[frame_idx];
                        let img = ColorImage::from_rgba_unmultiplied([f.width, f.height], &f.rgba);
                        anim.texture.set(img, TextureOptions::LINEAR);
                        anim.uploaded_frame = frame_idx;
                    }
                    let f = &anim.frames[anim.uploaded_frame.min(anim.frames.len().saturating_sub(1))];
                    let size = Vec2::new(f.width as f32, f.height as f32);
                    let delay = Duration::from_millis(next_delay_ms);
                    ctx.request_repaint_after(delay);
                    return Some((anim.texture.id(), size, Some(delay)));
                }
                Some(AnimatedBgState::Static(tex)) => {
                    return Some((tex.id(), tex.size_vec2(), None));
                }
                Some(AnimatedBgState::Loading) | Some(AnimatedBgState::Failed) => {
                    return None;
                }
                None => {}
            }
        }

        {
            let mut inf = self.animated_inflight.lock().unwrap();
            if !inf.insert(key.to_string()) {
                return None;
            }
        }
        self.animated_gifs
            .lock()
            .unwrap()
            .insert(key.to_string(), AnimatedBgState::Loading);

        self.spawn_gif_background_fetch(ctx, key);
        None
    }

    fn spawn_gif_background_fetch(self: &Arc<Self>, ctx: &egui::Context, path_or_url: &str) {
        let this = self.clone();
        let key_owned = path_or_url.to_string();
        let egui_ctx = ctx.clone();
        let http_sem = self.http_sem.clone();
        let decode_sem = self.decode_sem.clone();
        self.runtime.spawn(async move {
            let bytes = if key_owned.starts_with("http://") || key_owned.starts_with("https://") {
                let _http_permit = http_sem.acquire().await.ok();
                http_get_bytes(&this.client, &key_owned, 10).await
            } else if std::path::Path::new(&key_owned).exists() {
                tokio::fs::read(&key_owned).await.ok()
            } else {
                None
            };

            let decoded = if let Some(raw_bytes) = bytes {
                let _decode_permit = decode_sem.acquire().await.ok();
                tokio::task::spawn_blocking(move || {
                    decode_gif_background(&raw_bytes, MAX_GIF_DIM, MAX_GIF_FRAMES)
                })
                .await
                .ok()
                .flatten()
            } else {
                None
            };

            this.animated_inflight.lock().unwrap().remove(&key_owned);
            this.animated_completed
                .lock()
                .unwrap()
                .push(PendingAnimatedBg {
                    key: key_owned,
                    result: decoded,
                });
            egui_ctx.request_repaint();
        });
    }

    fn get_with_limit(
        self: &Arc<Self>,
        ctx: &egui::Context,
        url: &str,
        cache_key: &str,
        need_large: bool,
        max_large_dim: u32,
    ) -> Option<(CoverArt, ArtPalette)> {
        if url.is_empty() {
            return None;
        }
        {
            let map = self.entries.lock().unwrap();
            match map.get(cache_key) {
                Some(CoverState::Ready { art, palette, last_seen_ms }) => {
                    last_seen_ms.store(cache_now_ms(), Ordering::Relaxed);
                    // True LRU touch when key is in the oldest half of the deque so active
                    // visible covers stay hot without mutex churn on every single frame.
                    if let Ok(mut lru) = self.lru.try_lock() {
                        let half = lru.len() / 2;
                        if let Some(pos) = lru.iter().take(half).position(|k| k == cache_key) {
                            if let Some(k) = lru.remove(pos) {
                                lru.push_back(k);
                            }
                        }
                    }
                    return Some((art.clone(), *palette));
                }
                Some(CoverState::Loading) | Some(CoverState::Failed) => return None,
                None => {}
            }
        }
        {
            let mut inf = self.inflight.lock().unwrap();
            if !inf.insert(cache_key.to_string()) {
                return None;
            }
        }
        self.entries
            .lock()
            .unwrap()
            .insert(cache_key.to_string(), CoverState::Loading);

        self.spawn_fetch(ctx, url, cache_key, cache_key, need_large, max_large_dim);
        None
    }

    fn spawn_fetch(
        self: &Arc<Self>,
        ctx: &egui::Context,
        url: &str,
        cache_key: &str,
        inflight_key: &str,
        need_large: bool,
        max_large_dim: u32,
    ) {
        let this = self.clone();
        let req_url = url.to_string();
        let key_owned = cache_key.to_string();
        let inf_owned = inflight_key.to_string();
        let egui_ctx = ctx.clone();
        let http_sem = self.http_sem.clone();
        let decode_sem = self.decode_sem.clone();
        let disk_dir = self.disk_dir.clone();
        self.runtime.spawn(async move {
            let decoded = fetch_and_decode(
                &this.client,
                &req_url,
                disk_dir.as_deref(),
                need_large,
                max_large_dim,
                &http_sem,
                &decode_sem,
            )
            .await;
            this.inflight.lock().unwrap().remove(&inf_owned);
            match decoded {
                Some((small, medium, large, palette)) => {
                    this.completed.lock().unwrap().push(PendingImage {
                        cache_key: key_owned,
                        small: Some(small),
                        medium: Some(medium),
                        large,
                        palette,
                    });
                }
                None => {
                    this.completed.lock().unwrap().push(PendingImage {
                        cache_key: key_owned,
                        small: None,
                        medium: None,
                        large: None,
                        palette: ArtPalette {
                            rgb: Color32::from_rgb(120, 120, 120),
                            accent: Color32::from_rgb(212, 212, 212),
                            dark: Color32::from_rgb(38, 38, 42),
                        },
                    });
                }
            }
            egui_ctx.request_repaint();
        });
    }
}

fn prune_disk_cache(cache_dir: &std::path::Path) {
    prune_disk_cache_limits(cache_dir, MAX_DISK_CACHE_FILES, MAX_DISK_CACHE_BYTES);
}

fn prune_disk_cache_limits(cache_dir: &std::path::Path, max_files: usize, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(cache_dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let t = meta
                .modified()
                .or_else(|_| meta.accessed())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((t, meta.len(), e.path()))
        })
        .collect();
    let mut total_bytes: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if files.len() <= max_files && total_bytes <= max_bytes {
        return;
    }
    files.sort_by_key(|(t, _, _)| *t);
    let mut remaining = files.len();
    for (_, len, p) in files {
        if remaining <= max_files && total_bytes <= max_bytes {
            break;
        }
        if std::fs::remove_file(p).is_ok() {
            remaining = remaining.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(len);
        }
    }
}

/// Upgrades Google/YouTube Music low-res cover URLs (`=w60-h60`, `=w120-h120`, `=s120`)
/// to at least `target_size` without ever downscaling already-larger URLs.
pub fn upgrade_cover_url(url: &str, target_size: u32) -> String {
    set_cover_url_size(url, target_size, false)
}

/// Rewrites Google/YouTube Music cover URLs (`=w<N>-h<M>`, `=s<N>`) to the optimal size for
/// the requested display tier (e.g. `300px` for fast grid cards, `544px` for Now Playing, `1000px` for banners).
fn set_cover_url_size(url: &str, target_size: u32, allow_downscale: bool) -> String {
    if !(url.contains("googleusercontent.com/") || url.contains("ggpht.com/")) {
        return url.to_string();
    }
    if let Some(pos) = url.rfind("=w") {
        let rest = &url[pos + 2..];
        let w_digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !w_digits.is_empty() {
            let after_w = &rest[w_digits.len()..];
            if let Some(after_h_prefix) = after_w.strip_prefix("-h") {
                let h_digits: String = after_h_prefix.chars().take_while(|c| c.is_ascii_digit()).collect();
                if !h_digits.is_empty() {
                    let cur_w = w_digits.parse::<u32>().unwrap_or(0);
                    let cur_h = h_digits.parse::<u32>().unwrap_or(cur_w);
                    let suffix = &after_h_prefix[h_digits.len()..];
                    if cur_w == cur_h {
                        if cur_w < target_size || (allow_downscale && cur_w > target_size) {
                            return format!("{}=w{target_size}-h{target_size}{suffix}", &url[..pos]);
                        }
                    } else if cur_w < target_size {
                        return format!("{}=w{target_size}-h{target_size}{suffix}", &url[..pos]);
                    } else if allow_downscale && cur_h > target_size && cur_w > 0 && cur_h > 0 {
                        // Preserve aspect ratio on wide Google banners when downscaling
                        let new_w = ((cur_w as u64 * target_size as u64) / cur_h as u64).max(target_size as u64);
                        return format!("{}=w{new_w}-h{target_size}{suffix}", &url[..pos]);
                    }
                    return url.to_string();
                }
            }
        }
    }
    if let Some(pos) = url.rfind("=s") {
        let rest = &url[pos + 2..];
        let s_digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !s_digits.is_empty() {
            let cur_s = s_digits.parse::<u32>().unwrap_or(0);
            if cur_s < target_size || (allow_downscale && cur_s > target_size) {
                let suffix = &rest[s_digits.len()..];
                return format!("{}=s{target_size}{suffix}", &url[..pos]);
            }
        }
    }
    url.to_string()
}

fn extract_ytimg_id(url: &str) -> Option<&str> {
    let start = if let Some(p) = url.find("ytimg.com/vi/") {
        p + 13
    } else if let Some(p) = url.find("ytimg.com/vi_webp/") {
        p + 18
    } else {
        return None;
    };
    let vid = url[start..].split('/').next()?;
    if vid.len() >= 6 && vid.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        Some(vid)
    } else {
        None
    }
}

/// Builds prioritized HD YouTube thumbnail candidates (`maxresdefault` -> `sddefault` -> `hqdefault` -> original).
#[cfg(test)]
pub fn ytimg_hd_candidates(url: &str) -> Vec<String> {
    if let Some(vid) = extract_ytimg_id(url) {
        let mut out = vec![
            format!("https://i.ytimg.com/vi/{vid}/maxresdefault.jpg"),
            format!("https://i.ytimg.com/vi/{vid}/sddefault.jpg"),
            format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"),
        ];
        if !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
        return out;
    }
    vec![url.to_string()]
}

/// Stable offline filename for a cover URL (matches offlineExtras.ts coverKey logic:
/// strips size suffixes so any resolution request hits the same cached file).
pub fn offline_cover_filename(url: &str) -> Option<String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    if let Some(pos) = url.find("ytimg.com/vi/") {
        let rest = &url[pos + 13..];
        if let Some(id) = rest.split('/').next() {
            if id.len() >= 6 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return Some(format!("yt_{id}.jpg"));
            }
        }
    }
    if let Some(pos) = url.find("ytimg.com/vi_webp/") {
        let rest = &url[pos + 18..];
        if let Some(id) = rest.split('/').next() {
            if id.len() >= 6 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return Some(format!("yt_{id}.jpg"));
            }
        }
    }
    let clean = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url);
    let base = if let Some(eq_idx) = clean.rfind('=') {
        if clean.contains("googleusercontent.com") || clean.contains("ggpht.com") {
            &clean[..eq_idx]
        } else {
            clean
        }
    } else {
        clean
    };
    let mut h: u64 = 14695981039346656037;
    for b in base.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    Some(format!("art_{h:016x}.jpg"))
}

pub async fn save_offline_cover(client: &reqwest::Client, covers_dir: &std::path::Path, url: &str) {
    let Some(fname) = offline_cover_filename(url) else {
        return;
    };
    let path = covers_dir.join(fname);
    if path.exists() {
        return;
    }
    let _ = tokio::fs::create_dir_all(covers_dir).await;
    if let Some(bytes) = fetch_raw_bytes(client, url).await {
        if bytes.len() > 1500 {
            let _ = tokio::fs::write(&path, bytes).await;
        }
    }
}

pub async fn fetch_raw_bytes(client: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
    fetch_raw_bytes_tier(client, url, 544, true).await
}

async fn http_get_bytes(client: &reqwest::Client, url: &str, timeout_secs: u64) -> Option<Vec<u8>> {
    let resp = tokio::time::timeout(
        std::time::Duration::from_secs(timeout_secs),
        client.get(url).send(),
    )
    .await
    .ok()?
    .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let b = resp.bytes().await.ok()?;
    if b.is_empty() {
        None
    } else {
        Some(b.to_vec())
    }
}

async fn fetch_raw_bytes_tier(
    client: &reqwest::Client,
    url: &str,
    target_size: u32,
    hd_ytimg: bool,
) -> Option<Vec<u8>> {
    if url.starts_with("http://") || url.starts_with("https://") {
        if let Some(vid) = extract_ytimg_id(url) {
            if !hd_ytimg {
                // Fast 1-RTT card/row path: `hqdefault.jpg` ALWAYS exists (no 404 retries, ~14 KB,
                // crops to 480x270 — razor sharp on every card and list row).
                let hq = format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg");
                if let Some(b) = http_get_bytes(client, &hq, 5).await {
                    return Some(b);
                }
                return http_get_bytes(client, url, 5).await;
            }
            // Foreground HD path: race maxresdefault + sddefault in parallel (1 single RTT instead of 3!).
            let maxres = format!("https://i.ytimg.com/vi/{vid}/maxresdefault.jpg");
            let sd = format!("https://i.ytimg.com/vi/{vid}/sddefault.jpg");
            let (r_max, r_sd) = tokio::join!(
                http_get_bytes(client, &maxres, 5),
                http_get_bytes(client, &sd, 5),
            );
            // YouTube returns a tiny ~1.1 KB 120x90 placeholder JPEG when maxres/sd doesn't exist.
            if let Some(b) = r_max.filter(|b| b.len() >= 2600) {
                return Some(b);
            }
            if let Some(b) = r_sd.filter(|b| b.len() >= 2600) {
                return Some(b);
            }
            let hq = format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg");
            if let Some(b) = http_get_bytes(client, &hq, 5).await {
                return Some(b);
            }
            return http_get_bytes(client, url, 5).await;
        }

        let sized = set_cover_url_size(url, target_size, true);
        if sized != url {
            if let Some(b) = http_get_bytes(client, &sized, 6).await {
                return Some(b);
            }
        }
        http_get_bytes(client, url, 6).await
    } else if std::path::Path::new(url).exists() {
        tokio::fs::read(url).await.ok()
    } else {
        None
    }
}

fn rgba_to_mip(rgba: image::RgbaImage) -> MipRgba {
    let (rw, rh) = rgba.dimensions();
    MipRgba {
        rgba: rgba.into_raw(),
        width: rw as usize,
        height: rh as usize,
    }
}

fn resize_fit_rgba(
    img: &image::DynamicImage,
    max_dim: u32,
    filter: image::imageops::FilterType,
) -> image::RgbaImage {
    let (w, h) = (img.width(), img.height());
    if w > max_dim + 16 || h > max_dim + 16 {
        img.resize(max_dim, max_dim, filter).into_rgba8()
    } else {
        img.to_rgba8()
    }
}

/// Resizes by constraining the SHORTER side to `target_short` (capping the longer side at
/// `target_short * 2`). Skips resizing completely when the image is already within `tolerance`
/// (e.g. native `300x300` Google art or `480x270` cropped YouTube art -> 0ms resize!).
fn resize_short_side_rgba(
    img: &image::DynamicImage,
    target_short: u32,
    tolerance: u32,
    filter: image::imageops::FilterType,
) -> image::RgbaImage {
    let (w, h) = (img.width().max(1), img.height().max(1));
    let short = w.min(h);
    let long = w.max(h);
    let max_long = target_short.saturating_mul(2);
    if short <= target_short + tolerance && long <= max_long + tolerance * 2 {
        return img.to_rgba8();
    }
    let scale = (target_short as f32 / short as f32).min(max_long as f32 / long as f32);
    if scale < 0.999 {
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        img.resize_exact(nw, nh, filter).into_rgba8()
    } else {
        img.to_rgba8()
    }
}

/// Fast cascaded mip step directly from an existing `RgbaImage` (`medium -> small` or `large -> medium`).
fn cascade_short_side_rgba(
    src: &image::RgbaImage,
    target_short: u32,
    filter: image::imageops::FilterType,
) -> image::RgbaImage {
    let (w, h) = (src.width().max(1), src.height().max(1));
    let short = w.min(h);
    let long = w.max(h);
    let max_long = target_short.saturating_mul(2);
    if short <= target_short + 12 && long <= max_long + 24 {
        return src.clone();
    }
    let scale = (target_short as f32 / short as f32).min(max_long as f32 / long as f32);
    if scale < 0.999 {
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        image::imageops::resize(src, nw, nh, filter)
    } else {
        src.clone()
    }
}

#[cfg(test)]
fn resize_lanczos_short_side(img: &image::DynamicImage, target_short: u32) -> MipRgba {
    rgba_to_mip(resize_short_side_rgba(
        img,
        target_short,
        0,
        image::imageops::FilterType::CatmullRom,
    ))
}

/// Automatically trims pure-black top/bottom letterbox bars from 4:3 YouTube fallback thumbnails
/// (`hqdefault.jpg` 480x360, `sddefault.jpg` 640x480) so covers render full-bleed edge-to-edge.
pub(crate) fn crop_letterbox_bars(img: image::DynamicImage) -> image::DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w < 160 || h < 120 {
        return img;
    }
    let aspect = w as f32 / h as f32;
    if !(1.26..=1.42).contains(&aspect) {
        return img;
    }
    let band_h = (h as f32 * 0.11).round() as u32;
    if band_h < 8 || band_h * 3 >= h {
        return img;
    }
    let check_bars = |rgb: &image::RgbImage| -> bool {
        let avg_luma = |y_start: u32, y_end: u32| -> f32 {
            let mut sum: u64 = 0;
            let mut cnt: u64 = 0;
            let step_x = (w / 32).max(1);
            for y in y_start..y_end {
                let mut x = 0;
                while x < w {
                    let p = rgb.get_pixel(x, y);
                    sum += (p[0] as u64 * 299 + p[1] as u64 * 587 + p[2] as u64 * 114) / 1000;
                    cnt += 1;
                    x += step_x;
                }
            }
            if cnt == 0 { 0.0 } else { sum as f32 / cnt as f32 }
        };
        let top_luma = avg_luma(0, band_h);
        let bot_luma = avg_luma(h - band_h, h);
        let mid_luma = avg_luma(h / 4, (h * 3) / 4);
        top_luma < 12.0 && bot_luma < 12.0 && mid_luma > 18.0
    };
    let has_bars = if let Some(rgb) = img.as_rgb8() {
        check_bars(rgb)
    } else {
        check_bars(&img.to_rgb8())
    };
    if has_bars {
        // Trim 12.5% top and bottom (480x360 -> 480x270, 640x480 -> 640x360 pure 16:9)
        let trim = (h as f32 * 0.125).round() as u32;
        if h > trim * 2 + 32 {
            return img.crop_imm(0, trim, w, h - trim * 2);
        }
    }
    img
}

async fn fetch_and_decode(
    client: &reqwest::Client,
    url: &str,
    disk_dir: Option<&std::path::Path>,
    need_large: bool,
    max_large_dim: u32,
    http_sem: &Arc<Semaphore>,
    decode_sem: &Arc<Semaphore>,
) -> Option<(MipRgba, MipRgba, Option<MipRgba>, ArtPalette)> {
    let target_url_px = if !need_large {
        192
    } else if max_large_dim >= 700 {
        720
    } else {
        448
    };
    let min_acceptable_dim = if !need_large {
        176
    } else if max_large_dim >= 700 {
        520
    } else {
        380
    };

    let offline_path = disk_dir
        .zip(offline_cover_filename(url))
        .map(|(dir, fname)| dir.join(fname));
    let cache_path = disk_dir
        .zip(offline_cover_filename(url))
        .map(|(dir, fname)| dir.join("cache").join(fname));

    // 1. Check permanent offline dir first, then fast SSD thumbnail cache (~0.5ms).
    let mut disk_bytes: Option<Vec<u8>> = None;
    let mut from_offline_dir = false;
    for (idx, p_opt) in [offline_path.as_ref(), cache_path.as_ref()].into_iter().enumerate() {
        if let Some(p) = p_opt {
            if let Ok(b) = tokio::fs::read(p).await {
                if b.len() > 512 {
                    disk_bytes = Some(b);
                    from_offline_dir = idx == 0;
                    break;
                }
            }
        }
    }

    let mut need_network = disk_bytes.is_none();
    if let Some(ref b) = disk_bytes {
        if url.starts_with("http") {
            let dims = image::ImageReader::new(std::io::Cursor::new(b))
                .with_guessed_format()
                .ok()
                .and_then(|r| r.into_dimensions().ok());
            if dims.is_some_and(|(w, h)| w.max(h) < min_acceptable_dim) {
                need_network = true;
            }
        }
    }

    let bytes = if need_network {
        let fetched = {
            let _http_permit = http_sem.acquire().await.ok();
            fetch_raw_bytes_tier(client, url, target_url_px, need_large).await
        };
        match (fetched, disk_bytes) {
            (Some(net_b), Some(old_b)) if net_b.len() <= old_b.len() && !need_large => old_b,
            (Some(net_b), _) => {
                // Persist asynchronously to SSD cache (never blocks display)
                if url.starts_with("http") && net_b.len() > 1024 {
                    let save_target = if from_offline_dir {
                        offline_path.clone()
                    } else {
                        cache_path.clone()
                    };
                    if let Some(sp) = save_target {
                        let to_write = net_b.clone();
                        tokio::spawn(async move {
                            if let Some(parent) = sp.parent() {
                                let _ = tokio::fs::create_dir_all(parent).await;
                            }
                            let _ = tokio::fs::write(&sp, to_write).await;
                        });
                    }
                }
                net_b
            }
            (None, Some(old_b)) => old_b,
            (None, None) => return None,
        }
    } else {
        disk_bytes?
    };

    // 2. Fast CPU decode + cascaded mip generation bounded by CPU decode semaphore only.
    let _decode_permit = decode_sem.acquire().await.ok();
    let is_ytimg = url.contains("ytimg.com/");
    tokio::task::spawn_blocking(move || {
        let raw_img = image::load_from_memory(&bytes).ok()?;
        let img = if is_ytimg {
            crop_letterbox_bars(raw_img)
        } else {
            raw_img
        };
        let (large_mip, med_rgba) = if need_large {
            let lg_rgba = if max_large_dim >= 700 {
                resize_fit_rgba(&img, max_large_dim, image::imageops::FilterType::CatmullRom)
            } else {
                resize_short_side_rgba(&img, max_large_dim, 16, image::imageops::FilterType::CatmullRom)
            };
            let md = cascade_short_side_rgba(&lg_rgba, 184, image::imageops::FilterType::Triangle);
            (Some(rgba_to_mip(lg_rgba)), md)
        } else {
            // Compact sharp card mip (~184px): cuts RGBA texture RAM nearly in half while staying crisp on 120-180px cards.
            let md = resize_short_side_rgba(&img, 184, 16, image::imageops::FilterType::CatmullRom);
            (None, md)
        };
        let sm_rgba = cascade_short_side_rgba(&med_rgba, 72, image::imageops::FilterType::Triangle);
        let palette = extract_palette_from_rgba(&sm_rgba);
        Some((rgba_to_mip(sm_rgba), rgba_to_mip(med_rgba), large_mip, palette))
    })
    .await
    .ok()
    .flatten()
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - rf).abs() < 1e-6 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-6 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h /= 6.0;
    (h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Color32 {
    let h = h.rem_euclid(1.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let ch = |n: f32| -> u8 {
        let k = (n + h * 12.0) % 12.0;
        let a = s * l.min(1.0 - l);
        let c = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (c * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(ch(0.0), ch(8.0), ch(4.0))
}

/// Center-crops wide thumbnails to their visible square artwork and downsamples the small mip
/// directly to 40x40 before running 24-hue-bucket weighted voting (matching `src/utils/artColors.ts`).
fn extract_palette_from_rgba(img: &image::RgbaImage) -> ArtPalette {
    let (iw, ih) = img.dimensions();
    let sample = if iw > 0 && ih > 0 && (iw as f32) > (ih as f32) * 1.15 {
        let side = ih;
        let x0 = (iw - side) / 2;
        let cropped = image::imageops::crop_imm(img, x0, 0, side, side).to_image();
        image::imageops::resize(&cropped, 40, 40, image::imageops::FilterType::Triangle)
    } else {
        image::imageops::resize(img, 40, 40, image::imageops::FilterType::Triangle)
    };
    extract_palette_40x40(sample.as_raw())
}

/// Exact port of `src/utils/artColors.ts`: 24 hue buckets weighted by saturation and
/// mid-lightness, ignoring pure black/white letterbox margins and single-pixel noise.
pub(crate) fn extract_palette_40x40(rgba: &[u8]) -> ArtPalette {
    #[derive(Clone, Copy, Default)]
    struct Bucket {
        w: f32,
        r: f32,
        g: f32,
        b: f32,
    }

    let mut buckets = [Bucket::default(); 24];
    let mut grey = Bucket::default();

    for px in rgba.chunks_exact(4) {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        if a < 200 {
            continue;
        }
        let (h, s, l) = rgb_to_hsl(r, g, b);
        if !(0.08..=0.95).contains(&l) {
            continue;
        }
        if s < 0.18 {
            grey.w += 1.0;
            grey.r += r as f32;
            grey.g += g as f32;
            grey.b += b as f32;
            continue;
        }
        let w = (s * (1.0 - (l - 0.5).abs() * 1.2)).max(0.02);
        let idx = ((h * 24.0).floor() as usize) % 24;
        buckets[idx].w += w;
        buckets[idx].r += r as f32 * w;
        buckets[idx].g += g as f32 * w;
        buckets[idx].b += b as f32 * w;
    }

    // Choose winning hue cluster with gentle circular smoothing so reds split across
    // the 0°/360° wrap seam (bucket 0 & bucket 23) never lose to a smaller color.
    let mut best_idx = 0usize;
    let mut best_score = -1.0_f32;
    for i in 0..24 {
        let prev = buckets[(i + 23) % 24].w;
        let next = buckets[(i + 1) % 24].w;
        let score = buckets[i].w + 0.35 * (prev + next);
        if buckets[i].w > 0.0 && score > best_score {
            best_score = score;
            best_idx = i;
        }
    }

    let best = buckets[best_idx];
    // Combine immediately adjacent red-seam / twin bucket only when choosing mean if best is small
    let colourful = best.w > 4.0;
    let (dom_r, dom_g, dom_b) = if colourful {
        (
            (best.r / best.w).round().clamp(0.0, 255.0) as u8,
            (best.g / best.w).round().clamp(0.0, 255.0) as u8,
            (best.b / best.w).round().clamp(0.0, 255.0) as u8,
        )
    } else if grey.w > 0.0 {
        (
            (grey.r / grey.w).round().clamp(0.0, 255.0) as u8,
            (grey.g / grey.w).round().clamp(0.0, 255.0) as u8,
            (grey.b / grey.w).round().clamp(0.0, 255.0) as u8,
        )
    } else {
        return ArtPalette {
            rgb: Color32::from_rgb(120, 120, 120),
            accent: Color32::from_rgb(212, 212, 212),
            dark: Color32::from_rgb(38, 38, 42),
        };
    };

    let (h, s, _l) = rgb_to_hsl(dom_r, dom_g, dom_b);
    let accent = if colourful {
        hsl_to_rgb(h, s.clamp(0.55, 0.90), 0.60)
    } else {
        Color32::from_rgb(212, 212, 212) // #d4d4d4
    };
    let dark = hsl_to_rgb(h, if colourful { s.min(0.60) } else { 0.05 }, 0.16);
    ArtPalette {
        rgb: Color32::from_rgb(dom_r, dom_g, dom_b),
        accent,
        dark,
    }
}

fn object_cover_uv(tex_size: [usize; 2], target_rect: Rect) -> Rect {
    let tw = tex_size[0].max(1) as f32;
    let th = tex_size[1].max(1) as f32;
    let tex_aspect = tw / th;
    let dst_aspect = (target_rect.width() / target_rect.height().max(1.0)).max(0.01);

    if (tex_aspect - dst_aspect).abs() < 0.01 {
        return Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    }
    if tex_aspect > dst_aspect {
        // Wider texture: crop horizontally.
        let keep = (dst_aspect / tex_aspect).clamp(0.1, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(Pos2::new(pad, 0.0), Pos2::new(1.0 - pad, 1.0))
    } else {
        // Taller texture: crop vertically.
        let keep = (tex_aspect / dst_aspect).clamp(0.1, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(Pos2::new(0.0, pad), Pos2::new(1.0, 1.0 - pad))
    }
}

pub fn paint_vertical_gradient(
    painter: &egui::Painter,
    rect: Rect,
    top_color: Color32,
    bottom_color: Color32,
) {
    let mut mesh = Mesh::default();
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_top(),
        uv: egui::epaint::WHITE_UV,
        color: top_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_top(),
        uv: egui::epaint::WHITE_UV,
        color: top_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: bottom_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: bottom_color,
    });
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
    painter.add(mesh);
}

pub fn paint_horizontal_gradient(
    painter: &egui::Painter,
    rect: Rect,
    left_color: Color32,
    right_color: Color32,
) {
    let mut mesh = Mesh::default();
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_top(),
        uv: egui::epaint::WHITE_UV,
        color: left_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_top(),
        uv: egui::epaint::WHITE_UV,
        color: right_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: right_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: left_color,
    });
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
    painter.add(mesh);
}

pub fn paint_rounded_cover(
    painter: &egui::Painter,
    rect: Rect,
    rounding: f32,
    art: Option<&CoverArt>,
    fallback_bg: Color32,
    fallback_fg: Color32,
) {
    let cr = CornerRadius::same(rounding.round().clamp(0.0, 255.0) as u8);
    paint_cover_with_corners(painter, rect, cr, art, fallback_bg, fallback_fg, true);
}

/// Paints a background wallpaper texture (`TextureId` + pixel size) with `object-fit: cover`
/// aspect-ratio cropping so both animated GIFs and static HD wallpapers fill `rect` seamlessly.
pub fn paint_background_texture(
    painter: &egui::Painter,
    rect: Rect,
    tex_id: egui::TextureId,
    tex_size: Vec2,
) {
    let uv = object_cover_uv(
        [
            tex_size.x.round().max(1.0) as usize,
            tex_size.y.round().max(1.0) as usize,
        ],
        rect,
    );
    painter.add(
        egui::epaint::RectShape::filled(rect, CornerRadius::ZERO, Color32::WHITE)
            .with_texture(tex_id, uv),
    );
}

fn is_gif_path_or_url(path_or_url: &str) -> bool {
    let clean = path_or_url
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    clean.to_ascii_lowercase().ends_with(".gif")
}

fn normalize_gif_delay_ms(numer: u32, denom: u32) -> u64 {
    if numer == 0 || denom == 0 {
        return DEFAULT_GIF_DELAY_MS;
    }
    let ms = ((numer as u64) + (denom as u64) / 2) / (denom as u64);
    ms.clamp(MIN_GIF_DELAY_MS, MAX_GIF_DELAY_MS)
}

/// Computes `(active_frame_index, ms_until_next_frame)` for a looping GIF timeline.
fn gif_frame_at_elapsed(delays_ms: &[u64], elapsed_ms: u64) -> (usize, u64) {
    if delays_ms.is_empty() {
        return (0, DEFAULT_GIF_DELAY_MS);
    }
    if delays_ms.len() == 1 {
        return (0, delays_ms[0].clamp(MIN_GIF_DELAY_MS, MAX_GIF_DELAY_MS));
    }
    let total: u64 = delays_ms
        .iter()
        .copied()
        .map(|d| d.max(1))
        .fold(0u64, |acc, d| acc.saturating_add(d));
    if total == 0 {
        return (0, DEFAULT_GIF_DELAY_MS);
    }
    let pos = elapsed_ms % total;
    let mut acc: u64 = 0;
    for (idx, &raw_d) in delays_ms.iter().enumerate() {
        let d = raw_d.max(1);
        let end = acc.saturating_add(d);
        if pos < end {
            return (idx, (end - pos).max(1));
        }
        acc = end;
    }
    (0, delays_ms[0].max(1))
}

fn resize_rgba_fit(rgba: image::RgbaImage, max_dim: u32) -> image::RgbaImage {
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 || (w <= max_dim && h <= max_dim) {
        return rgba;
    }
    let scale = (max_dim as f32 / w as f32).min(max_dim as f32 / h as f32);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::Triangle)
}

fn decode_gif_background(
    bytes: &[u8],
    max_dim: u32,
    max_frames: usize,
) -> Option<DecodedBackground> {
    use image::AnimationDecoder;

    if max_frames > 0 {
        if let Ok(decoder) = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)) {
            let mut frames = Vec::new();
            let mut total_bytes: usize = 0;
            for frame_res in decoder.into_frames().take(max_frames) {
                let Ok(frame) = frame_res else {
                    break;
                };
                let (num, den) = frame.delay().numer_denom_ms();
                let delay_ms = normalize_gif_delay_ms(num, den);
                let buf = frame.into_buffer();
                if buf.width() == 0 || buf.height() == 0 {
                    continue;
                }
                let resized = resize_rgba_fit(buf, max_dim);
                let mip = rgba_to_mip(resized);
                let frame_bytes = mip.rgba.len();
                if !frames.is_empty() && total_bytes.saturating_add(frame_bytes) > MAX_GIF_TOTAL_BYTES {
                    break;
                }
                total_bytes = total_bytes.saturating_add(frame_bytes);
                frames.push(DecodedGifFrame {
                    mip,
                    delay_ms,
                });
            }
            if frames.len() >= 2 {
                return Some(DecodedBackground::Animated(frames));
            }
            if let Some(single) = frames.into_iter().next() {
                return Some(DecodedBackground::Static(single.mip));
            }
        }
    }

    // Fallback for static PNG/JPG/WebP (or misnamed static image)
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = resize_fit_rgba(&img, max_dim, image::imageops::FilterType::CatmullRom);
    if rgba.width() == 0 || rgba.height() == 0 {
        return None;
    }
    Some(DecodedBackground::Static(rgba_to_mip(rgba)))
}

pub fn paint_cover_with_corners(
    painter: &egui::Painter,
    rect: Rect,
    cr: CornerRadius,
    art: Option<&CoverArt>,
    fallback_bg: Color32,
    fallback_fg: Color32,
    draw_border: bool,
) {
    if let Some(a) = art {
        let ppp = painter.ctx().pixels_per_point().max(1.0);
        let t = a.for_extent(rect.width().max(rect.height()) * ppp);
        let uv = object_cover_uv(t.size(), rect);
        painter.add(
            egui::epaint::RectShape::filled(rect, cr, Color32::WHITE).with_texture(t.id(), uv),
        );
        if draw_border {
            painter.rect_stroke(
                rect,
                cr,
                egui::Stroke::new(1.0_f32, Color32::from_white_alpha(20)),
                egui::StrokeKind::Inside,
            );
        }
    } else {
        painter.rect_filled(rect, cr, fallback_bg);
        icons::paint(
            painter,
            Icon::Disc,
            rect.center(),
            (rect.height() * 0.42).clamp(14.0, 40.0),
            with_alpha(fallback_fg, 140),
        );
    }
}

/// Paints a smooth spinning circular vinyl disc matching DesktopFrame's Now Playing style.
#[allow(clippy::too_many_arguments)]
pub fn paint_spinning_vinyl(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    angle_rad: f32,
    art: Option<&CoverArt>,
    accent: Color32,
    card_bg: Color32,
    primary_bg: Color32,
    is_playing: bool,
    pulse_t: f32,
) {
    // Lightweight ambient ring behind the vinyl (2 soft rings instead of 5 full-radius alpha
    // fills — avoids overflowing parent bounds and cuts CPU software overdraw by ~65%).
    let halo_alpha = if is_playing {
        (36.0 + 16.0 * pulse_t.sin().abs()) as u8
    } else {
        14
    };
    for (scale, mult) in [(1.10, 0.35), (1.04, 0.72)] {
        painter.circle_filled(
            center,
            radius * scale,
            with_alpha(accent, ((halo_alpha as f32) * mult) as u8),
        );
    }

    if let Some(a) = art {
        let ppp = painter.ctx().pixels_per_point().max(1.0);
        let t = a.for_extent(radius * 2.3 * ppp);
        let [tw, th] = t.size();
        let tex_aspect = tw.max(1) as f32 / th.max(1) as f32;
        let (u_scale, v_scale) = if tex_aspect > 1.0 {
            (0.5 / tex_aspect, 0.5)
        } else {
            (0.5, 0.5 * tex_aspect)
        };

        const SEGMENTS: usize = 48;
        let mut mesh = Mesh::with_texture(t.id());
        let (sin_a, cos_a) = angle_rad.sin_cos();

        mesh.vertices.push(egui::epaint::Vertex {
            pos: center,
            uv: Pos2::new(0.5, 0.5),
            color: Color32::WHITE,
        });
        for i in 0..=SEGMENTS {
            let theta = (i as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
            let (st, ct) = theta.sin_cos();
            let pos = center + Vec2::new(ct * radius, st * radius);
            let rx = ct * cos_a - st * sin_a;
            let ry = ct * sin_a + st * cos_a;
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: Pos2::new(0.5 + u_scale * rx, 0.5 + v_scale * ry),
                color: Color32::WHITE,
            });
        }
        for i in 1..=SEGMENTS {
            mesh.add_triangle(0, i as u32, (i + 1) as u32);
        }
        painter.add(mesh);
    } else {
        painter.circle_filled(center, radius, card_bg);
        icons::paint(
            painter,
            Icon::Disc,
            center,
            radius * 0.65,
            with_alpha(accent, 180),
        );
    }

    // Outer border (border-4 border-app-card) + centered spindle cutout (w-9 h-9 bg-app-primary border-2 border-app-card)
    painter.circle_stroke(center, radius, egui::Stroke::new(4.0_f32, card_bg));
    let spindle_r = (radius * 0.145).clamp(14.0, 20.0);
    painter.circle_filled(center, spindle_r, primary_bg);
    painter.circle_stroke(center, spindle_r, egui::Stroke::new(2.0_f32, card_bg));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_cover_filename_normalizes_google_sizes() {
        let small = offline_cover_filename("https://lh3.googleusercontent.com/abcXYZ=w120-h120-l90-rj");
        let large = offline_cover_filename("https://lh3.googleusercontent.com/abcXYZ=w544-h544-l90-rj");
        assert!(small.is_some());
        assert_eq!(small, large);
        assert_eq!(offline_cover_filename("not-a-url"), None);
    }

    #[test]
    fn palette_extraction_matches_dominant_hue_and_ignores_outlier_speckles() {
        // 99% deep blue cover + 4 neon-green outlier noise pixels (old algorithm picked neon green!)
        let mut rgba = Vec::with_capacity(40 * 40 * 4);
        for i in 0..(40 * 40) {
            if i < 4 {
                rgba.extend_from_slice(&[0, 255, 0, 255]); // tiny neon-green speckle
            } else {
                rgba.extend_from_slice(&[24, 96, 214, 255]); // dominant royal blue
            }
        }
        let pal = extract_palette_40x40(&rgba);
        assert!(pal.rgb.b() > pal.rgb.r() + 100 && pal.rgb.b() > pal.rgb.g() + 80);
        assert!(pal.accent.b() > pal.accent.r() + 60);
        assert!(pal.dark.b() > pal.dark.r() + 20 && pal.dark.b() > pal.dark.g());

        // Red cover split across 0°/360° seam (pure crimson + warm red) must extract red, not washed salmon
        let mut red_rgba = Vec::with_capacity(40 * 40 * 4);
        for i in 0..(40 * 40) {
            if i % 2 == 0 {
                red_rgba.extend_from_slice(&[215, 18, 28, 255]);
            } else {
                red_rgba.extend_from_slice(&[218, 26, 16, 255]);
            }
        }
        let rpal = extract_palette_40x40(&red_rgba);
        assert!(rpal.dark.r() > rpal.dark.g() * 2 && rpal.dark.r() > rpal.dark.b() * 2);
        assert!(rpal.accent.r() > rpal.accent.g() + 80);

        // Monochrome greyscale cover with 2 random pink artifact pixels must stay neutral grey
        let mut mono = Vec::with_capacity(40 * 40 * 4);
        for i in 0..(40 * 40) {
            if i < 2 {
                mono.extend_from_slice(&[255, 0, 200, 255]);
            } else {
                mono.extend_from_slice(&[110, 110, 110, 255]);
            }
        }
        let mpal = extract_palette_40x40(&mono);
        assert_eq!(mpal.accent, Color32::from_rgb(212, 212, 212));
        assert!((mpal.dark.r() as i16 - mpal.dark.b() as i16).abs() <= 4);
    }

    #[test]
    fn hi_res_url_upgrade_and_letterbox_crop_work() {
        assert_eq!(
            upgrade_cover_url("https://lh3.googleusercontent.com/abc=w120-h120-l90-rj", 544),
            "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj"
        );
        assert_eq!(
            upgrade_cover_url("https://yt3.ggpht.com/xyz=s60-c-k-c0x00ffffff-no-rj", 544),
            "https://yt3.ggpht.com/xyz=s544-c-k-c0x00ffffff-no-rj"
        );
        // Never downscale already-larger URLs in upgrade_cover_url
        assert_eq!(
            upgrade_cover_url("https://lh3.googleusercontent.com/abc=w1000-h1000-l90-rj", 544),
            "https://lh3.googleusercontent.com/abc=w1000-h1000-l90-rj"
        );
        // Right-sizing for fast card grid fetches (300px) works on both squares and wide banners
        assert_eq!(
            set_cover_url_size("https://lh3.googleusercontent.com/abc=w544-h544-l90-rj", 300, true),
            "https://lh3.googleusercontent.com/abc=w300-h300-l90-rj"
        );
        assert_eq!(
            set_cover_url_size("https://lh3.googleusercontent.com/abc=w1200-h600-l90-rj", 300, true),
            "https://lh3.googleusercontent.com/abc=w600-h300-l90-rj"
        );
        let cands = ytimg_hd_candidates("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg");
        assert_eq!(cands[0], "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg");
        assert_eq!(cands[1], "https://i.ytimg.com/vi/dQw4w9WgXcQ/sddefault.jpg");

        // 480x360 letterboxed image (45px pure black top/bottom, bright center) trims to 480x270
        let mut lb = image::RgbImage::new(480, 360);
        for y in 45..315 {
            for x in 0..480 {
                lb.put_pixel(x, y, image::Rgb([180, 90, 60]));
            }
        }
        let cropped = crop_letterbox_bars(image::DynamicImage::ImageRgb8(lb));
        assert_eq!((cropped.width(), cropped.height()), (480, 270));

        // 16:9 HD thumbnail preserves full short-side resolution for crisp square cropping
        let hd169 = image::DynamicImage::ImageRgb8(image::RgbImage::new(1280, 720));
        let med = resize_lanczos_short_side(&hd169, 280);
        assert_eq!((med.width, med.height), (498, 280));
        let lg = resize_lanczos_short_side(&hd169, 544);
        assert_eq!((lg.width, lg.height), (967, 544));
    }

    #[test]
    fn gif_timing_clamping_and_looping_math() {
        assert!(is_gif_path_or_url("C:\\wallpapers\\nebula.gif"));
        assert!(is_gif_path_or_url("https://cdn.example.com/bg/loop.GIF?v=2#top"));
        assert!(!is_gif_path_or_url("C:\\wallpapers\\nebula.png"));
        assert!(!is_gif_path_or_url("https://cdn.example.com/bg/photo.webp?fmt=gif"));

        // Delay clamping to 20ms..=2000ms and 0ms -> 100ms default
        assert_eq!(normalize_gif_delay_ms(0, 1), DEFAULT_GIF_DELAY_MS);
        assert_eq!(normalize_gif_delay_ms(50, 0), DEFAULT_GIF_DELAY_MS);
        assert_eq!(normalize_gif_delay_ms(5, 1), MIN_GIF_DELAY_MS);
        assert_eq!(normalize_gif_delay_ms(10, 1), MIN_GIF_DELAY_MS);
        assert_eq!(normalize_gif_delay_ms(80, 1), 80);
        assert_eq!(normalize_gif_delay_ms(100, 3), 33);
        assert_eq!(normalize_gif_delay_ms(5000, 1), MAX_GIF_DELAY_MS);

        // Looping timeline math across frame boundaries and multiple wraps
        let delays = [100u64, 200, 50]; // total = 350ms
        assert_eq!(gif_frame_at_elapsed(&delays, 0), (0, 100));
        assert_eq!(gif_frame_at_elapsed(&delays, 40), (0, 60));
        assert_eq!(gif_frame_at_elapsed(&delays, 99), (0, 1));
        assert_eq!(gif_frame_at_elapsed(&delays, 100), (1, 200));
        assert_eq!(gif_frame_at_elapsed(&delays, 250), (1, 50));
        assert_eq!(gif_frame_at_elapsed(&delays, 300), (2, 50));
        assert_eq!(gif_frame_at_elapsed(&delays, 349), (2, 1));
        // Seamless loop wrap
        assert_eq!(gif_frame_at_elapsed(&delays, 350), (0, 100));
        assert_eq!(gif_frame_at_elapsed(&delays, 350 * 4 + 120), (1, 180));
        // Empty / single-frame edge cases never panic
        assert_eq!(gif_frame_at_elapsed(&[], 500), (0, DEFAULT_GIF_DELAY_MS));
        assert_eq!(gif_frame_at_elapsed(&[120], 9999), (0, 120));
    }

    #[test]
    fn gif_background_decoder_handles_animation_caps_and_static_fallback() {
        let make_gif = |frame_specs: &[(u32, u32, [u8; 4], u32)]| -> Vec<u8> {
            let mut buf = Vec::new();
            {
                let mut enc = image::codecs::gif::GifEncoder::new(&mut buf);
                for &(w, h, rgba, delay_ms) in frame_specs {
                    let img = image::RgbaImage::from_pixel(w, h, image::Rgba(rgba));
                    let frame = image::Frame::from_parts(
                        img,
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(delay_ms, 1),
                    );
                    enc.encode_frame(frame).expect("encode gif frame");
                }
            }
            buf
        };

        // 1. Multi-frame animated GIF: verifies dimension cap, frame cap, and delay clamping
        let anim_bytes = make_gif(&[
            (64, 32, [200, 40, 40, 255], 10),   // clamped up to 20ms
            (64, 32, [40, 200, 40, 255], 120),  // preserved at 120ms
            (64, 32, [40, 40, 200, 255], 4000), // clamped down to 2000ms
            (64, 32, [200, 200, 40, 255], 80),  // truncated by max_frames = 3
        ]);
        match decode_gif_background(&anim_bytes, 32, 3) {
            Some(DecodedBackground::Animated(frames)) => {
                assert_eq!(frames.len(), 3);
                assert_eq!((frames[0].mip.width, frames[0].mip.height), (32, 16));
                assert_eq!(frames[0].delay_ms, MIN_GIF_DELAY_MS);
                assert_eq!(frames[1].delay_ms, 120);
                assert_eq!(frames[2].delay_ms, MAX_GIF_DELAY_MS);
            }
            _ => panic!("expected animated multi-frame GIF decode"),
        }

        // 2. Single-frame GIF falls back cleanly to Static (no repaint loop)
        let single_gif = make_gif(&[(40, 20, [100, 120, 220, 255], 100)]);
        match decode_gif_background(&single_gif, MAX_GIF_DIM, MAX_GIF_FRAMES) {
            Some(DecodedBackground::Static(mip)) => {
                assert_eq!((mip.width, mip.height), (40, 20));
            }
            _ => panic!("expected single-frame GIF to fall back to Static"),
        }

        // 3. Static PNG bytes fall back cleanly to Static
        let mut png_bytes = Vec::new();
        let png_img = image::RgbaImage::from_pixel(48, 24, image::Rgba([20, 180, 160, 255]));
        image::DynamicImage::ImageRgba8(png_img)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .expect("encode png");
        match decode_gif_background(&png_bytes, MAX_GIF_DIM, MAX_GIF_FRAMES) {
            Some(DecodedBackground::Static(mip)) => {
                assert_eq!((mip.width, mip.height), (48, 24));
            }
            _ => panic!("expected static PNG to fall back to Static"),
        }

        // 4. Corrupt bytes return None safely without panicking
        assert!(decode_gif_background(b"not a valid image", MAX_GIF_DIM, MAX_GIF_FRAMES).is_none());
    }

    #[test]
    fn prune_disk_cache_limits_enforces_byte_budget_oldest_first() {
        let dir = std::env::temp_dir().join(format!(
            "frf_covers_prune_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.jpg"), vec![0u8; 60]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        std::fs::write(dir.join("b.jpg"), vec![0u8; 60]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        std::fs::write(dir.join("c.jpg"), vec![0u8; 60]).unwrap();

        prune_disk_cache_limits(&dir, 10, 120);
        assert!(!dir.join("a.jpg").exists(), "oldest file should be pruned to meet byte budget");
        assert!(dir.join("b.jpg").exists());
        assert!(dir.join("c.jpg").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
