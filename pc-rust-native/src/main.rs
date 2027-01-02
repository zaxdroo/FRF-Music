#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../../pc-rust/src/audio.rs"]
mod audio;
#[path = "../../pc-rust/src/mirrors.rs"]
mod mirrors;
#[path = "../../pc-rust/src/models.rs"]
mod models;
#[path = "../../pc-rust/src/storage.rs"]
mod storage;
#[path = "../../pc-rust/src/update.rs"]
mod update;

mod cast;
mod covers;
mod device_sync;
mod effects;
mod i18n;
mod icons;
mod js_decipher;
mod lyric_card;
mod lyrics;
mod native_downloads;
mod native_player;
mod playlist_share;
mod sw_host;
mod theme;
mod ui;
mod ui_modals;
mod ui_widgets;
mod win_integration;
mod yt_native;

use covers::CoverCache;
use egui::{IconData, Vec2, ViewportBuilder};
use global_hotkey::hotkey::{Code, HotKey};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use mirrors::DEFAULT_WEB_UA;
use native_downloads::DownloadManager;
use native_player::NativePlayer;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use storage::Store;
use tray_icon::menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon as TrayIcon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use ui::{FrfNativeApp, ShellCmd, GLOBAL_SHELL_QUEUE};
use yt_native::YouTubeEngine;

pub(crate) const APP_ICON_PNG: &[u8] = include_bytes!("../../src-tauri/icons/128x128.png");

fn load_icons(bg: [u8; 3], fg: [u8; 3]) -> (Option<IconData>, Option<TrayIcon>) {
    if let Some((raw, w, h)) = win_integration::render_themed_icon_rgba(APP_ICON_PNG, bg, fg) {
        let egui_icon = Some(IconData {
            rgba: raw.clone(),
            width: w,
            height: h,
        });
        let tray_icon = TrayIcon::from_rgba(raw, w, h).ok();
        return (egui_icon, tray_icon);
    }
    if let Ok(img) = image::load_from_memory(APP_ICON_PNG) {
        let rgba = img.into_rgba8();
        let (w, h) = rgba.dimensions();
        let raw = rgba.into_raw();
        let egui_icon = Some(IconData {
            rgba: raw.clone(),
            width: w,
            height: h,
        });
        let tray_icon = TrayIcon::from_rgba(raw, w, h).ok();
        return (egui_icon, tray_icon);
    }
    (None, None)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let is_snapshot = args.get(1).map(|s| s.as_str()) == Some("--snapshot");
    let startup_paths: Vec<PathBuf> = args
        .iter()
        .skip(1)
        .filter(|a| !a.starts_with("--"))
        .map(PathBuf::from)
        .collect();

    // After an update: wait for the old app to close and remove its exe.
    let just_updated = args.iter().any(|a| a == "--after-update");
    if !is_snapshot {
        if let Ok(exe) = std::env::current_exe() {
            update::finish_update(&exe, just_updated);
        }
    }

    // Enforce single-instance guard & forward CLI paths to an already-running primary instance.
    // Skipped for headless --snapshot invocations. Right after an update, retry briefly in case
    // the previous process is still releasing its mutex.
    let _single_instance_guard = if is_snapshot {
        None
    } else {
        let mut acquired = None;
        let max_tries = if just_updated { 20 } else { 1 };
        for attempt in 0..max_tries {
            match win_integration::try_acquire_single_instance(&startup_paths) {
                win_integration::SingleInstanceResult::Primary(guard) => {
                    acquired = Some(guard);
                    break;
                }
                win_integration::SingleInstanceResult::AlreadyRunning if attempt + 1 < max_tries => {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                win_integration::SingleInstanceResult::AlreadyRunning => return,
            }
        }
        acquired
    };

    // Cap worker & blocking thread pools: a desktop audio player is I/O-bound and does not
    // need many Tokio threads (cuts OS thread stacks & per-thread heap arenas significantly).
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .enable_all()
        .build()
        .expect("tokio runtime");
    let handle = rt.handle().clone();

    let http_client = reqwest::Client::builder()
        .user_agent(DEFAULT_WEB_UA)
        .tcp_nodelay(true)
        .connect_timeout(std::time::Duration::from_secs(5))
        .pool_max_idle_per_host(3)
        .pool_idle_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("reqwest client");

    let store = Store::load_default();
    let youtube = YouTubeEngine::new(http_client.clone(), store.clone());
    youtube.warmup(&handle);
    let downloads = DownloadManager::new(http_client.clone(), store.clone(), youtube.clone());
    let player = NativePlayer::start(
        store,
        youtube,
        downloads,
        http_client.clone(),
        handle.clone(),
    )
    .expect("audio player initialization");

    let covers = CoverCache::new_with_dir(http_client, handle, Some(player.store.data_dir.join("covers")));
    let shell_queue = Arc::new(Mutex::new(VecDeque::<ShellCmd>::new()));
    let _ = GLOBAL_SHELL_QUEUE.set(shell_queue.clone());
    let home_picks = Arc::new(Mutex::new(Vec::new()));

    if is_snapshot {
        let out_path = args.get(2).map(|s| s.as_str()).unwrap_or("snapshot.png");
        let tab = args.get(3).map(|s| s.as_str());
        if let Err(err) = sw_host::render_snapshot_png(out_path, tab, move |egui_ctx| {
            FrfNativeApp::new(egui_ctx, player, covers, shell_queue, home_picks)
        }) {
            eprintln!("Snapshot error: {err}");
            std::process::exit(1);
        }
        return;
    }

    // Wire single-instance IPC wake & Windows SMTC media transport controls to NativePlayer.
    let p_ipc = player.clone();
    win_integration::register_ipc_player_repaint(move || {
        p_ipc.repaint();
    });

    win_integration::register_smtc_callbacks(win_integration::SmtcCallbacks {
        play: {
            let p = player.clone();
            Arc::new(move || {
                if !p.cached_snapshot().is_playing {
                    p.toggle_play();
                }
            })
        },
        pause: {
            let p = player.clone();
            Arc::new(move || {
                if p.cached_snapshot().is_playing {
                    p.toggle_play();
                }
            })
        },
        stop: {
            let p = player.clone();
            Arc::new(move || p.stop_playback())
        },
        next: {
            let p = player.clone();
            Arc::new(move || p.next_track())
        },
        previous: {
            let p = player.clone();
            Arc::new(move || p.previous_track())
        },
        seek: {
            let p = player.clone();
            Arc::new(move |secs| p.seek_to(secs))
        },
    });

    let init_pal = theme::resolve_palette(&player.store.data.read().unwrap().settings, None);
    let init_icon_bg = [init_pal.highlight.r(), init_pal.highlight.g(), init_pal.highlight.b()];
    let init_icon_fg = [
        init_pal.text_inverse.r(),
        init_pal.text_inverse.g(),
        init_pal.text_inverse.b(),
    ];
    win_integration::seed_theme_icon_colors(init_icon_bg, init_icon_fg);
    let (win_icon, tray_icon_img) = load_icons(init_icon_bg, init_icon_fg);

    // System Tray setup
    let tray_menu = Menu::new();
    let play_pause_item = MenuItem::with_id("play_pause", "Play / Pause", true, None);
    let next_item = MenuItem::with_id("next", "Next Track", true, None);
    let prev_item = MenuItem::with_id("prev", "Previous Track", true, None);
    let sep_item = PredefinedMenuItem::separator();
    let show_item = MenuItem::with_id("show", "Show FRF Music", true, None);
    let mini_item = MenuItem::with_id("mini", "Mini Player", true, None);
    let quit_item = MenuItem::with_id("quit", "Quit FRF Music", true, None);
    let _ = tray_menu.append_items(&[
        &play_pause_item as &dyn IsMenuItem,
        &next_item,
        &prev_item,
        &sep_item,
        &show_item,
        &mini_item,
        &quit_item,
    ]);

    let q_menu = shell_queue.clone();
    let p_menu = player.clone();
    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
        match ev.id.0.as_str() {
            "play_pause" => {
                p_menu.toggle_play();
                return;
            }
            "next" => {
                p_menu.next_track();
                return;
            }
            "prev" => {
                p_menu.previous_track();
                return;
            }
            "show" => {
                q_menu.lock().unwrap().push_back(ShellCmd::ShowMain);
                win_integration::request_show_main_window();
            }
            "mini" => {
                q_menu.lock().unwrap().push_back(ShellCmd::ToggleMini);
                win_integration::request_wake_shell();
            }
            "quit" => {
                q_menu.lock().unwrap().push_back(ShellCmd::Quit);
                win_integration::request_force_quit();
            }
            _ => return,
        }
        p_menu.repaint();
    }));

    let q_tray = shell_queue.clone();
    let p_tray = player.clone();
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = ev
        {
            q_tray.lock().unwrap().push_back(ShellCmd::ShowMain);
            win_integration::request_show_main_window();
            p_tray.repaint();
        }
    }));

    let mut tray_builder = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_menu_on_left_click(false)
        .with_tooltip("FRF Music");
    if let Some(ico) = tray_icon_img {
        tray_builder = tray_builder.with_icon(ico);
    }
    if let Ok(tray_icon) = tray_builder.build() {
        win_integration::register_tray_icon(tray_icon);
    }

    // Global media keys
    let hk_mgr = GlobalHotKeyManager::new().ok();
    let hk_play = HotKey::new(None, Code::MediaPlayPause);
    let hk_next = HotKey::new(None, Code::MediaTrackNext);
    let hk_prev = HotKey::new(None, Code::MediaTrackPrevious);
    let id_play = hk_play.id();
    let id_next = hk_next.id();
    let id_prev = hk_prev.id();
    if let Some(ref mgr) = hk_mgr {
        let _ = mgr.register(hk_play);
        let _ = mgr.register(hk_next);
        let _ = mgr.register(hk_prev);
    }
    let p_hk = player.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
        if ev.state != HotKeyState::Pressed {
            return;
        }
        if ev.id == id_play {
            p_hk.toggle_play();
        } else if ev.id == id_next {
            p_hk.next_track();
        } else if ev.id == id_prev {
            p_hk.previous_track();
        }
    }));

    let mut viewport = ViewportBuilder::default()
        .with_title("FRF Music")
        // The app draws its own title bar so it matches the theme.
        .with_decorations(false)
        .with_inner_size(Vec2::new(1280.0, 800.0))
        .with_min_inner_size(Vec2::new(940.0, 620.0));
    if let Some(ico) = win_icon {
        viewport = viewport.with_icon(Arc::new(ico));
    }

    let mut startup_links = Vec::new();
    let mut startup_file_args = Vec::new();
    for p in startup_paths {
        let s = p.to_string_lossy();
        if playlist_share::is_frf_share_link(&s) {
            startup_links.push(s.into_owned());
        } else {
            startup_file_args.push(p);
        }
    }
    if !is_snapshot {
        std::thread::spawn(win_integration::register_url_protocol);
    }
    let startup_audio = effects::collect_audio_files_recursive(&startup_file_args);

    if let Err(err) = sw_host::run_native_software(viewport, move |egui_ctx| {
        let mut app = FrfNativeApp::new(egui_ctx, player, covers, shell_queue, home_picks);
        app.queue_startup_paths(startup_audio);
        app.queue_startup_links(startup_links);
        app
    }) {
        eprintln!("FRF Music exited with error: {err}");
        std::process::exit(1);
    }
}
