use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SINGLE_INSTANCE_IPC_FILENAME: &str = "instance.ipc";
const MAX_IPC_LINE_BYTES: usize = 1024 * 1024;
const MAX_DISCORD_FRAME_BYTES: usize = 1024 * 1024;
const DEFAULT_DISCORD_CLIENT_ID: &str = "1340789123456789012";
const DISCORD_RECONNECT_BACKOFF: Duration = Duration::from_secs(15);

const DISCORD_OP_HANDSHAKE: u32 = 0;
const DISCORD_OP_FRAME: u32 = 1;
const DISCORD_OP_CLOSE: u32 = 2;
const DISCORD_OP_PING: u32 = 3;
const DISCORD_OP_PONG: u32 = 4;

// ---------------------------------------------------------------------------
// Close-to-Tray, Force Quit, and Host Wake Signaling
// ---------------------------------------------------------------------------

static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(false);
static FORCE_QUIT: AtomicBool = AtomicBool::new(false);
static PENDING_SHOW_MAIN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostWakeEvent {
    ShowMain,
    ForceQuit,
    WakeShell,
    TrayTooltipUpdated,
    ThemeIconUpdated,
}

static HOST_WAKE: OnceLock<Box<dyn Fn(HostWakeEvent) + Send + Sync>> = OnceLock::new();

pub fn register_host_wake<F>(cb: F)
where
    F: Fn(HostWakeEvent) + Send + Sync + 'static,
{
    let _ = HOST_WAKE.set(Box::new(cb));
}

fn emit_host_event(ev: HostWakeEvent) {
    if let Some(cb) = HOST_WAKE.get() {
        cb(ev);
    }
}

pub fn set_close_to_tray(enabled: bool) {
    CLOSE_TO_TRAY.store(enabled, Ordering::Relaxed);
}

pub fn is_close_to_tray() -> bool {
    CLOSE_TO_TRAY.load(Ordering::Relaxed)
}

pub fn request_force_quit() {
    FORCE_QUIT.store(true, Ordering::SeqCst);
    emit_host_event(HostWakeEvent::ForceQuit);
}

pub fn is_force_quit_requested() -> bool {
    FORCE_QUIT.load(Ordering::SeqCst)
}

pub fn request_show_main_window() {
    PENDING_SHOW_MAIN.store(true, Ordering::SeqCst);
    emit_host_event(HostWakeEvent::ShowMain);
}

pub fn take_pending_show_main_window() -> bool {
    PENDING_SHOW_MAIN.swap(false, Ordering::SeqCst)
}

pub fn request_wake_shell() {
    emit_host_event(HostWakeEvent::WakeShell);
}

/// Compacts the Win32 process heap and asks Windows' memory manager to trim unused working-set
/// pages (safe, documented Win32 APIs) after idle / background / cache eviction passes.
pub fn trim_process_working_set() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn GetProcessHeap() -> isize;
            fn HeapCompact(h_heap: isize, dw_flags: u32) -> usize;
            fn SetProcessWorkingSetSize(
                h_process: isize,
                dw_minimum_working_set_size: usize,
                dw_maximum_working_set_size: usize,
            ) -> i32;
        }
        unsafe {
            let heap = GetProcessHeap();
            if heap != 0 {
                let _ = HeapCompact(heap, 0);
            }
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}

/// Returns current process `(working_set_mb, private_bytes_mb)` using Win32 `K32GetProcessMemoryInfo`.
pub fn process_memory_usage_mb() -> Option<(f32, f32)> {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct ProcessMemoryCountersEx {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
            private_usage: usize,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32GetProcessMemoryInfo(
                h_process: isize,
                ppsmem_counters: *mut ProcessMemoryCountersEx,
                cb: u32,
            ) -> i32;
        }
        let mut counters = ProcessMemoryCountersEx {
            cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
            ..Default::default()
        };
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        if ok != 0 {
            const MIB: f32 = 1024.0 * 1024.0;
            return Some((
                counters.working_set_size as f32 / MIB,
                counters.private_usage as f32 / MIB,
            ));
        }
        None
    }
    #[cfg(not(windows))]
    {
        None
    }
}

// ---------------------------------------------------------------------------
// Dynamic System Tray Tooltip (Main-Thread Owned TrayIcon + Deduplication)
// ---------------------------------------------------------------------------

thread_local! {
    static MAIN_TRAY_ICON: RefCell<Option<tray_icon::TrayIcon>> = const { RefCell::new(None) };
}

static LAST_TRAY_TOOLTIP: Mutex<String> = Mutex::new(String::new());
static PENDING_TRAY_TOOLTIP: Mutex<Option<String>> = Mutex::new(None);
static LAST_THEME_ICON: Mutex<Option<([u8; 3], [u8; 3])>> = Mutex::new(None);
static PENDING_THEME_ICON: Mutex<Option<([u8; 3], [u8; 3])>> = Mutex::new(None);

pub fn seed_theme_icon_colors(bg: [u8; 3], fg: [u8; 3]) {
    *LAST_THEME_ICON.lock().unwrap_or_else(|e| e.into_inner()) = Some((bg, fg));
}

pub fn update_app_icon_colors(bg: [u8; 3], fg: [u8; 3]) {
    {
        let mut last = LAST_THEME_ICON.lock().unwrap_or_else(|e| e.into_inner());
        if *last == Some((bg, fg)) {
            return;
        }
        *last = Some((bg, fg));
    }
    {
        let mut pending = PENDING_THEME_ICON
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *pending = Some((bg, fg));
    }
    emit_host_event(HostWakeEvent::ThemeIconUpdated);
}

pub fn take_pending_theme_icon() -> Option<([u8; 3], [u8; 3])> {
    PENDING_THEME_ICON
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

pub fn set_tray_icon_rgba(rgba: Vec<u8>, width: u32, height: u32) {
    if let Ok(icon) = tray_icon::Icon::from_rgba(rgba, width, height) {
        MAIN_TRAY_ICON.with(|slot| {
            if let Some(tray) = slot.borrow().as_ref() {
                let _ = tray.set_icon(Some(icon));
            }
        });
    }
}

/// Renders a crisp rounded-square RGBA app icon using `bg` for the badge and
/// `fg` for the musical-note glyph extracted from `png_bytes`.
pub fn render_themed_icon_rgba(
    png_bytes: &[u8],
    bg: [u8; 3],
    fg: [u8; 3],
) -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(png_bytes).ok()?;
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    let side = w.min(h) as f32;
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let half = side * 0.5 - 1.0;
    let rad = side * 0.24;
    let bg_luma = (0.299 * bg[0] as f32 + 0.587 * bg[1] as f32 + 0.114 * bg[2] as f32) / 255.0;
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];

    for y in 0..h {
        for x in 0..w {
            let px = (x as f32 + 0.5 - cx).abs();
            let py = (y as f32 + 0.5 - cy).abs();
            let qx = px - (half - rad);
            let qy = py - (half - rad);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
            let bg_a = (0.5 - d).clamp(0.0, 1.0);
            let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
            if bg_a <= 0.001 {
                continue;
            }
            let src = rgba.get_pixel(x, y);
            let orig_a = src[3] as f32 / 255.0;
            let lum =
                (0.299 * src[0] as f32 + 0.587 * src[1] as f32 + 0.114 * src[2] as f32) / 255.0;
            let note_a = ((lum - 0.35) / 0.55).clamp(0.0, 1.0) * orig_a;

            let (mut br, mut bg_c, mut bb) = (bg[0] as f32, bg[1] as f32, bg[2] as f32);
            // Subtle outer border for very bright badges (e.g., Classic Black) on light taskbars.
            if bg_luma > 0.80 && d > -1.8 {
                let rim = ((d + 1.8) / 1.8).clamp(0.0, 1.0) * 0.32;
                br = br * (1.0 - rim) + 95.0 * rim;
                bg_c = bg_c * (1.0 - rim) + 95.0 * rim;
                bb = bb * (1.0 - rim) + 108.0 * rim;
            }

            out[idx] = (fg[0] as f32 * note_a + br * (1.0 - note_a)).round() as u8;
            out[idx + 1] = (fg[1] as f32 * note_a + bg_c * (1.0 - note_a)).round() as u8;
            out[idx + 2] = (fg[2] as f32 * note_a + bb * (1.0 - note_a)).round() as u8;
            out[idx + 3] = (bg_a * 255.0).round() as u8;
        }
    }
    Some((out, w, h))
}

pub fn register_tray_icon(icon: tray_icon::TrayIcon) {
    MAIN_TRAY_ICON.with(|slot| {
        *slot.borrow_mut() = Some(icon);
    });
    flush_pending_tray_tooltip();
}

pub fn clear_tray_icon() {
    MAIN_TRAY_ICON.with(|slot| {
        let _ = slot.borrow_mut().take();
    });
}

fn normalize_tray_tooltip(raw: &str) -> String {
    let collapsed = raw
        .replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return String::from("FRF Music");
    }
    // Win32 NOTIFYICONDATAW::szTip holds 128 UTF-16 code units including NUL (max 127).
    const MAX_UTF16: usize = 127;
    if collapsed.encode_utf16().count() <= MAX_UTF16 {
        return collapsed;
    }
    let mut out = String::new();
    let mut units = 0usize;
    // Reserve 1 UTF-16 unit for trailing ellipsis '…' (U+2026).
    for ch in collapsed.chars() {
        let ch_units = ch.len_utf16();
        if units + ch_units > MAX_UTF16 - 1 {
            break;
        }
        out.push(ch);
        units += ch_units;
    }
    out.push('…');
    out
}

pub fn update_tray_tooltip(text: &str) {
    let normalized = normalize_tray_tooltip(text);
    {
        let mut last = LAST_TRAY_TOOLTIP.lock().unwrap_or_else(|e| e.into_inner());
        if *last == normalized {
            return;
        }
        *last = normalized.clone();
    }
    {
        let mut pending = PENDING_TRAY_TOOLTIP
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *pending = Some(normalized);
    }
    emit_host_event(HostWakeEvent::TrayTooltipUpdated);
}

pub fn flush_pending_tray_tooltip() {
    let next = PENDING_TRAY_TOOLTIP
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let Some(tip) = next else {
        return;
    };
    MAIN_TRAY_ICON.with(|slot| {
        if let Some(ref tray) = *slot.borrow() {
            let _ = tray.set_tooltip(Some(&tip));
        }
    });
}

// ---------------------------------------------------------------------------
// Single-Instance Guard & Loopback IPC Forwarding
// ---------------------------------------------------------------------------

static INCOMING_PATHS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static IPC_PLAYER_REPAINT: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

pub fn register_ipc_player_repaint<F>(cb: F)
where
    F: Fn() + Send + Sync + 'static,
{
    let _ = IPC_PLAYER_REPAINT.set(Box::new(cb));
}

pub fn drain_incoming_paths() -> Vec<PathBuf> {
    let mut guard = INCOMING_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *guard)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct IpcEndpoint {
    port: u16,
    pid: u32,
    token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct SingleInstanceMessage {
    token: String,
    show: bool,
    paths: Vec<String>,
}

fn serialize_ipc_endpoint(ep: &IpcEndpoint) -> Result<String, String> {
    serde_json::to_string(ep).map_err(|e| format!("serialize ipc endpoint failed: {e}"))
}

fn parse_ipc_endpoint(raw: &str) -> Result<IpcEndpoint, String> {
    let ep: IpcEndpoint =
        serde_json::from_str(raw.trim()).map_err(|e| format!("parse ipc endpoint failed: {e}"))?;
    if ep.port == 0 || ep.token.trim().is_empty() {
        return Err(String::from("invalid ipc endpoint: missing port or token"));
    }
    Ok(ep)
}

fn serialize_ipc_message(msg: &SingleInstanceMessage) -> Result<String, String> {
    let mut line =
        serde_json::to_string(msg).map_err(|e| format!("serialize ipc message failed: {e}"))?;
    line.push('\n');
    Ok(line)
}

fn parse_ipc_message(line: &str) -> Result<SingleInstanceMessage, String> {
    if line.len() > MAX_IPC_LINE_BYTES {
        return Err(String::from("ipc message exceeds max length"));
    }
    let msg: SingleInstanceMessage = serde_json::from_str(line.trim())
        .map_err(|e| format!("parse ipc message failed: {e}"))?;
    if msg.token.trim().is_empty() {
        return Err(String::from("ipc message missing token"));
    }
    Ok(msg)
}

pub struct SingleInstanceGuard {
    ipc_file: PathBuf,
    token: String,
    stop_flag: Arc<AtomicBool>,
    port: u16,
    #[cfg(windows)]
    mutex_handle: isize,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if self.port != 0 {
            let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
            let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(50));
        }
        if let Ok(raw) = std::fs::read_to_string(&self.ipc_file) {
            if let Ok(ep) = parse_ipc_endpoint(&raw) {
                if ep.token == self.token {
                    let _ = std::fs::remove_file(&self.ipc_file);
                }
            }
        }
        #[cfg(windows)]
        {
            if self.mutex_handle != 0 && self.mutex_handle != -1 {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(
                        windows::Win32::Foundation::HANDLE(self.mutex_handle),
                    );
                }
                self.mutex_handle = 0;
            }
        }
    }
}

pub enum SingleInstanceResult {
    Primary(SingleInstanceGuard),
    AlreadyRunning,
}

fn resolve_startup_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("frfmusic://")
        || lower.starts_with("https://")
        || lower.starts_with("http://")
    {
        return path.to_path_buf();
    }
    if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    }
}

/// Registers the per-user `frfmusic://` URI scheme under HKCU so share links on
/// GitHub Pages can launch FRF Music directly without admin privileges.
pub fn register_url_protocol() {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe_s = exe.to_string_lossy();
        let cmd = format!("\"{exe_s}\" \"%1\"");
        let icon = format!("\"{exe_s}\",0");
        let entries: [(&str, &str, &str); 4] = [
            (r"HKCU\Software\Classes\frfmusic", "", "URL:FRF Music"),
            (r"HKCU\Software\Classes\frfmusic", "URL Protocol", ""),
            (r"HKCU\Software\Classes\frfmusic\DefaultIcon", "", &icon),
            (r"HKCU\Software\Classes\frfmusic\shell\open\command", "", &cmd),
        ];
        for (key, name, val) in entries {
            let mut c = std::process::Command::new("reg");
            c.args(["add", key]);
            if name.is_empty() {
                c.args(["/ve"]);
            } else {
                c.args(["/v", name]);
            }
            c.args(["/t", "REG_SZ", "/d", val, "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            let _ = c.status();
        }
    }
}

fn send_ipc_forward_once(ipc_file: &Path, startup_paths: &[PathBuf]) -> bool {
    let Ok(raw) = std::fs::read_to_string(ipc_file) else {
        return false;
    };
    let Ok(ep) = parse_ipc_endpoint(&raw) else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], ep.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    let paths: Vec<String> = startup_paths
        .iter()
        .map(|p| resolve_startup_path(p).to_string_lossy().into_owned())
        .collect();
    let msg = SingleInstanceMessage {
        token: ep.token,
        show: true,
        paths,
    };
    let Ok(payload) = serialize_ipc_message(&msg) else {
        return false;
    };
    if stream.write_all(payload.as_bytes()).is_err() {
        return false;
    }
    let _ = stream.flush();

    let mut ack = String::new();
    let mut reader = BufReader::new(stream);
    match reader.read_line(&mut ack) {
        Ok(n) if n > 0 && ack.trim() == "OK" => true,
        _ => false,
    }
}

fn forward_to_existing_instance(ipc_file: &Path, startup_paths: &[PathBuf]) -> bool {
    // Primary instance may have just acquired the mutex milliseconds ago and still be writing instance.ipc.
    for attempt in 0..16 {
        if send_ipc_forward_once(ipc_file, startup_paths) {
            return true;
        }
        if attempt < 15 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    false
}

fn write_ipc_endpoint_atomic(ipc_file: &Path, ep: &IpcEndpoint) {
    let Ok(json) = serialize_ipc_endpoint(ep) else {
        return;
    };
    if let Some(parent) = ipc_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = ipc_file.with_extension("ipc.tmp");
    if std::fs::write(&tmp, &json).is_ok() {
        if std::fs::rename(&tmp, ipc_file).is_ok() {
            return;
        }
        let _ = std::fs::remove_file(&tmp);
    }
    let _ = std::fs::write(ipc_file, &json);
}

fn handle_ipc_client(mut stream: TcpStream, expected_token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    let mut line = String::new();
    {
        let limited = (&stream).take((MAX_IPC_LINE_BYTES + 1) as u64);
        let mut reader = BufReader::new(limited);
        if reader.read_line(&mut line).is_err() || line.is_empty() {
            return;
        }
    }

    let Ok(msg) = parse_ipc_message(&line) else {
        return;
    };
    if msg.token != expected_token {
        return;
    }

    let _ = stream.write_all(b"OK\n");
    let _ = stream.flush();

    let raw_paths: Vec<PathBuf> = msg
        .paths
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .collect();
    let expanded = if raw_paths.is_empty() {
        Vec::new()
    } else {
        crate::effects::collect_audio_files_recursive(&raw_paths)
    };
    let has_paths = !expanded.is_empty();
    if has_paths {
        let mut queue = INCOMING_PATHS.lock().unwrap_or_else(|e| e.into_inner());
        queue.extend(expanded);
    }

    if msg.show || has_paths {
        if let Some(shell_q) = crate::ui::GLOBAL_SHELL_QUEUE.get() {
            shell_q
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(crate::ui::ShellCmd::ShowMain);
        }
        request_show_main_window();
        if let Some(repaint) = IPC_PLAYER_REPAINT.get() {
            repaint();
        }
    }
}

pub fn try_acquire_single_instance(startup_paths: &[PathBuf]) -> SingleInstanceResult {
    let ipc_file = crate::storage::app_data_dir().join(SINGLE_INSTANCE_IPC_FILENAME);

    #[cfg(windows)]
    let mutex_handle: isize = {
        use windows::core::w;
        use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;

        match unsafe { CreateMutexW(None, false, w!("Local\\FRFMusic-Native-SingleInstance-v1")) } {
            Ok(handle) => {
                let last_err = unsafe { GetLastError() };
                if last_err == ERROR_ALREADY_EXISTS {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    let _ = forward_to_existing_instance(&ipc_file, startup_paths);
                    return SingleInstanceResult::AlreadyRunning;
                }
                handle.0
            }
            Err(_) => {
                // Fallback to probing an active IPC listener if mutex creation failed unexpectedly.
                if send_ipc_forward_once(&ipc_file, startup_paths) {
                    return SingleInstanceResult::AlreadyRunning;
                }
                0
            }
        }
    };

    #[cfg(not(windows))]
    {
        if send_ipc_forward_once(&ipc_file, startup_paths) {
            return SingleInstanceResult::AlreadyRunning;
        }
    }

    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let token = format!("frf-{pid}-{nanos:x}");
    let stop_flag = Arc::new(AtomicBool::new(false));

    let port = match TcpListener::bind(("127.0.0.1", 0)) {
        Ok(listener) => {
            let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
            if bound_port != 0 {
                let ep = IpcEndpoint {
                    port: bound_port,
                    pid,
                    token: token.clone(),
                };
                write_ipc_endpoint_atomic(&ipc_file, &ep);

                let stop_clone = stop_flag.clone();
                let token_clone = token.clone();
                let _ = std::thread::Builder::new()
                    .name("frf-single-instance-ipc".into())
                    .spawn(move || {
                        for incoming in listener.incoming() {
                            if stop_clone.load(Ordering::SeqCst) {
                                break;
                            }
                            if let Ok(stream) = incoming {
                                handle_ipc_client(stream, &token_clone);
                            }
                        }
                    });
            }
            bound_port
        }
        Err(_) => 0,
    };

    SingleInstanceResult::Primary(SingleInstanceGuard {
        ipc_file,
        token,
        stop_flag,
        port,
        #[cfg(windows)]
        mutex_handle,
    })
}

// ---------------------------------------------------------------------------
// Now Playing State & Diffing (Shared by Discord RPC & Windows SMTC)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlayingUpdate {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
    pub playing: bool,
    pub elapsed_secs: f64,
    pub duration_secs: f64,
}

impl NowPlayingUpdate {
    fn has_track(&self) -> bool {
        !self.title.trim().is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NowPlayingDiff {
    metadata_changed: bool,
    playback_changed: bool,
    timeline_changed: bool,
}

impl NowPlayingDiff {
    fn any(self) -> bool {
        self.metadata_changed || self.playback_changed || self.timeline_changed
    }
}

fn diff_now_playing(
    prev: Option<&NowPlayingUpdate>,
    wall_elapsed_secs: f64,
    next: &NowPlayingUpdate,
) -> NowPlayingDiff {
    let Some(prev) = prev else {
        return NowPlayingDiff {
            metadata_changed: true,
            playback_changed: true,
            timeline_changed: true,
        };
    };

    let metadata_changed = prev.title != next.title
        || prev.artist != next.artist
        || prev.album != next.album
        || prev.cover_url != next.cover_url;

    let playback_changed = prev.playing != next.playing || prev.has_track() != next.has_track();

    let duration_changed = (next.duration_secs - prev.duration_secs).abs() > 1.0;
    let position_jumped = if prev.playing && next.playing {
        let expected = (prev.elapsed_secs + wall_elapsed_secs.max(0.0)).max(0.0);
        (next.elapsed_secs - expected).abs() > 2.5
    } else if !prev.playing && !next.playing {
        (next.elapsed_secs - prev.elapsed_secs).abs() > 1.5
    } else {
        true
    };

    NowPlayingDiff {
        metadata_changed,
        playback_changed,
        timeline_changed: duration_changed || position_jumped,
    }
}

static LAST_NOW_PLAYING: Mutex<Option<NowPlayingUpdate>> = Mutex::new(None);

pub fn update_now_playing(info: NowPlayingUpdate) {
    {
        let mut slot = LAST_NOW_PLAYING.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(info.clone());
    }
    if DISCORD_RPC_ENABLED.load(Ordering::Relaxed) {
        send_discord_cmd(DiscordCmd::Update(info.clone()));
    }
    #[cfg(windows)]
    {
        if SMTC_ENABLED.load(Ordering::Relaxed) || SMTC_TX.get().is_some() {
            send_smtc_cmd(SmtcCmd::Update(info));
        }
    }
}

// ---------------------------------------------------------------------------
// Discord Rich Presence (Pure-Rust Local IPC)
// ---------------------------------------------------------------------------

static DISCORD_RPC_ENABLED: AtomicBool = AtomicBool::new(false);
static DISCORD_TX: OnceLock<Mutex<mpsc::Sender<DiscordCmd>>> = OnceLock::new();

enum DiscordCmd {
    SetEnabled(bool),
    Update(NowPlayingUpdate),
}

fn ensure_discord_worker() -> &'static Mutex<mpsc::Sender<DiscordCmd>> {
    DISCORD_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<DiscordCmd>();
        let _ = std::thread::Builder::new()
            .name("frf-discord-rpc".into())
            .spawn(move || discord_worker_loop(rx));
        Mutex::new(tx)
    })
}

fn send_discord_cmd(cmd: DiscordCmd) {
    let tx = ensure_discord_worker();
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(cmd);
}

pub fn set_discord_rpc_enabled(enabled: bool) {
    DISCORD_RPC_ENABLED.store(enabled, Ordering::Relaxed);
    if enabled {
        let tx = ensure_discord_worker();
        let _ = tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(DiscordCmd::SetEnabled(true));
        if let Some(last) = LAST_NOW_PLAYING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            let _ = tx
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .send(DiscordCmd::Update(last));
        }
    } else if let Some(tx) = DISCORD_TX.get() {
        let _ = tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(DiscordCmd::SetEnabled(false));
    }
}

fn encode_discord_frame(opcode: u32, payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u32;
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn parse_discord_frame_header(header: [u8; 8]) -> Result<(u32, usize), String> {
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let payload_len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if payload_len > MAX_DISCORD_FRAME_BYTES {
        return Err(format!("discord frame payload too large: {payload_len}"));
    }
    Ok((opcode, payload_len))
}

#[cfg(test)]
fn decode_discord_frame(buf: &[u8]) -> Result<(u32, Vec<u8>, usize), String> {
    if buf.len() < 8 {
        return Err(String::from("truncated discord frame header"));
    }
    let header: [u8; 8] = [
        buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
    ];
    let (opcode, payload_len) = parse_discord_frame_header(header)?;
    let total = 8usize
        .checked_add(payload_len)
        .ok_or_else(|| String::from("discord frame size overflow"))?;
    if buf.len() < total {
        return Err(String::from("truncated discord frame body"));
    }
    Ok((opcode, buf[8..total].to_vec(), total))
}

fn write_discord_frame<W: Write>(writer: &mut W, opcode: u32, payload: &[u8]) -> std::io::Result<()> {
    let frame = encode_discord_frame(opcode, payload);
    writer.write_all(&frame)?;
    writer.flush()
}

fn read_discord_frame<R: Read>(reader: &mut R) -> std::io::Result<(u32, Vec<u8>)> {
    let mut header = [0u8; 8];
    reader.read_exact(&mut header)?;
    let (opcode, len) = parse_discord_frame_header(header)
        .map_err(|msg| std::io::Error::new(std::io::ErrorKind::InvalidData, msg))?;
    let mut payload = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut payload)?;
    }
    Ok((opcode, payload))
}

fn clamp_discord_field(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    let src = if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    };
    // Discord RPC requires string fields to be between 2 and 128 UTF-8 bytes.
    const MAX_BYTES: usize = 128;
    let mut out = if src.len() <= MAX_BYTES {
        src.to_string()
    } else {
        let mut s = String::new();
        // Reserve 3 bytes for '…' (U+2026).
        for ch in src.chars() {
            if s.len() + ch.len_utf8() > MAX_BYTES - 3 {
                break;
            }
            s.push(ch);
        }
        s.push('…');
        s
    };
    while out.len() < 2 {
        out.push(' ');
    }
    out
}

fn build_discord_activity_payload(
    info: &NowPlayingUpdate,
    pid: u32,
    now_unix_secs: u64,
    nonce: &str,
) -> serde_json::Value {
    let details = clamp_discord_field(&info.title, "FRF Music");
    let artist = info.artist.trim();
    let album = info.album.trim();
    let state_raw = match (artist.is_empty(), album.is_empty()) {
        (false, false) => format!("by {artist} · {album}"),
        (false, true) => format!("by {artist}"),
        (true, false) => album.to_string(),
        (true, true) => String::from("FRF Music"),
    };
    let state = clamp_discord_field(&state_raw, "FRF Music");

    let mut activity = serde_json::Map::new();
    // ActivityType::Listening = 2
    activity.insert(String::from("type"), serde_json::json!(2));
    activity.insert(String::from("details"), serde_json::json!(details));
    activity.insert(String::from("state"), serde_json::json!(state));

    if info.duration_secs.is_finite() && info.duration_secs > 1.0 {
        let elapsed = if info.elapsed_secs.is_finite() {
            info.elapsed_secs.clamp(0.0, info.duration_secs)
        } else {
            0.0
        };
        let now_i = now_unix_secs as i64;
        let start = (now_i - elapsed.round() as i64).max(0);
        let end = start + info.duration_secs.round().max(1.0) as i64;
        activity.insert(
            String::from("timestamps"),
            serde_json::json!({ "start": start, "end": end }),
        );
    }

    let mut assets = serde_json::Map::new();
    if let Some(ref url) = info.cover_url {
        let u = url.trim();
        if (u.starts_with("https://") || u.starts_with("http://")) && u.len() <= 256 {
            assets.insert(String::from("large_image"), serde_json::json!(u));
        }
    }
    let large_text = if !album.is_empty() {
        clamp_discord_field(album, "FRF Music")
    } else {
        String::from("FRF Music")
    };
    assets.insert(String::from("large_text"), serde_json::json!(large_text));
    activity.insert(String::from("assets"), serde_json::Value::Object(assets));

    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": serde_json::Value::Object(activity),
        },
        "nonce": nonce,
    })
}

fn build_discord_clear_payload(pid: u32, nonce: &str) -> serde_json::Value {
    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
        },
        "nonce": nonce,
    })
}

fn discord_client_id() -> String {
    std::env::var("FRF_DISCORD_CLIENT_ID")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from(DEFAULT_DISCORD_CLIENT_ID))
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct DiscordIpcClient {
    pipe: std::fs::File,
    nonce_counter: u64,
}

impl DiscordIpcClient {
    fn connect(client_id: &str) -> Option<Self> {
        #[cfg(windows)]
        let mut opened = None;
        #[cfg(windows)]
        {
            for idx in 0..=9 {
                let path = format!(r"\\.\pipe\discord-ipc-{idx}");
                if let Ok(file) = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&path)
                {
                    opened = Some(file);
                    break;
                }
            }
        }
        #[cfg(not(windows))]
        let opened: Option<std::fs::File> = None;

        let mut pipe = opened?;
        let handshake = serde_json::json!({
            "v": 1,
            "client_id": client_id,
        });
        let payload = serde_json::to_vec(&handshake).ok()?;
        write_discord_frame(&mut pipe, DISCORD_OP_HANDSHAKE, &payload).ok()?;

        let (op, body) = read_discord_frame(&mut pipe).ok()?;
        if op == DISCORD_OP_CLOSE {
            return None;
        }
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
            if v.get("evt").and_then(|e| e.as_str()) == Some("ERROR") {
                return None;
            }
        }
        Some(Self {
            pipe,
            nonce_counter: 1,
        })
    }

    fn send_json(&mut self, value: &serde_json::Value) -> Result<(), std::io::Error> {
        let bytes = serde_json::to_vec(value)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        write_discord_frame(&mut self.pipe, DISCORD_OP_FRAME, &bytes)?;

        // Read immediate response (handling PING frames cleanly if Discord sends one first).
        for _ in 0..4 {
            let (op, body) = read_discord_frame(&mut self.pipe)?;
            match op {
                DISCORD_OP_PING => {
                    write_discord_frame(&mut self.pipe, DISCORD_OP_PONG, &body)?;
                }
                DISCORD_OP_CLOSE => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::ConnectionReset,
                        "discord ipc closed",
                    ));
                }
                _ => return Ok(()),
            }
        }
        Ok(())
    }

    fn next_nonce(&mut self) -> String {
        self.nonce_counter = self.nonce_counter.wrapping_add(1);
        format!("frf-{}", self.nonce_counter)
    }

    fn set_activity(&mut self, info: &NowPlayingUpdate) -> Result<(), std::io::Error> {
        let nonce = self.next_nonce();
        let payload = build_discord_activity_payload(info, std::process::id(), unix_now_secs(), &nonce);
        self.send_json(&payload)
    }

    fn clear_activity(&mut self) -> Result<(), std::io::Error> {
        let nonce = self.next_nonce();
        let payload = build_discord_clear_payload(std::process::id(), &nonce);
        self.send_json(&payload)
    }
}

fn discord_worker_loop(rx: mpsc::Receiver<DiscordCmd>) {
    let client_id = discord_client_id();
    let mut enabled = DISCORD_RPC_ENABLED.load(Ordering::Relaxed);
    let mut conn: Option<DiscordIpcClient> = None;
    let mut last_connect_attempt: Option<Instant> = None;
    let mut latest_info: Option<NowPlayingUpdate> = None;
    let mut published: Option<(NowPlayingUpdate, Instant)> = None;
    let mut presence_active = false;

    loop {
        let cmd = if enabled && conn.is_none() && latest_info.as_ref().is_some_and(|i| i.playing && i.has_track()) {
            match rx.recv_timeout(DISCORD_RECONNECT_BACKOFF) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        };

        // Drain burst updates so we always act on the freshest track state.
        let mut pending = Vec::new();
        if let Some(c) = cmd {
            pending.push(c);
        }
        while let Ok(c) = rx.try_recv() {
            pending.push(c);
        }

        for item in pending {
            match item {
                DiscordCmd::SetEnabled(flag) => {
                    enabled = flag;
                    if !enabled {
                        if let Some(ref mut client) = conn {
                            if presence_active {
                                let _ = client.clear_activity();
                            }
                        }
                        conn = None;
                        published = None;
                        presence_active = false;
                        last_connect_attempt = None;
                    } else {
                        // Allow immediate connect attempt on re-enable.
                        last_connect_attempt = None;
                    }
                }
                DiscordCmd::Update(info) => {
                    latest_info = Some(info);
                }
            }
        }

        if !enabled {
            continue;
        }

        let Some(ref info) = latest_info else {
            continue;
        };

        let should_show = info.playing && info.has_track();
        if !should_show {
            if presence_active {
                if let Some(ref mut client) = conn {
                    if client.clear_activity().is_err() {
                        conn = None;
                    }
                }
                presence_active = false;
                published = None;
            }
            continue;
        }

        let needs_push = match published {
            Some((ref prev, pushed_at)) if conn.is_some() && presence_active => {
                diff_now_playing(Some(prev), pushed_at.elapsed().as_secs_f64(), info).any()
            }
            _ => true,
        };
        if !needs_push {
            continue;
        }

        if conn.is_none() {
            let backoff_active = last_connect_attempt
                .is_some_and(|t| t.elapsed() < DISCORD_RECONNECT_BACKOFF);
            if backoff_active {
                continue;
            }
            last_connect_attempt = Some(Instant::now());
            conn = DiscordIpcClient::connect(&client_id);
        }

        if let Some(ref mut client) = conn {
            if client.set_activity(info).is_ok() {
                published = Some((info.clone(), Instant::now()));
                presence_active = true;
            } else {
                conn = None;
                published = None;
                presence_active = false;
                last_connect_attempt = Some(Instant::now());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Windows SMTC (System Media Transport Controls — Taskbar Flyout & Lock Screen)
// ---------------------------------------------------------------------------

pub struct SmtcCallbacks {
    pub play: Arc<dyn Fn() + Send + Sync>,
    pub pause: Arc<dyn Fn() + Send + Sync>,
    pub stop: Arc<dyn Fn() + Send + Sync>,
    pub next: Arc<dyn Fn() + Send + Sync>,
    pub previous: Arc<dyn Fn() + Send + Sync>,
    pub seek: Arc<dyn Fn(f64) + Send + Sync>,
}

static SMTC_ENABLED: AtomicBool = AtomicBool::new(true);
static SMTC_CALLBACKS: OnceLock<SmtcCallbacks> = OnceLock::new();

pub fn register_smtc_callbacks(callbacks: SmtcCallbacks) {
    let _ = SMTC_CALLBACKS.set(callbacks);
}

#[cfg(windows)]
enum SmtcCmd {
    InitHwnd(isize),
    SetEnabled(bool),
    Update(NowPlayingUpdate),
}

#[cfg(windows)]
static SMTC_TX: OnceLock<Mutex<mpsc::Sender<SmtcCmd>>> = OnceLock::new();

#[cfg(windows)]
fn ensure_smtc_worker() -> &'static Mutex<mpsc::Sender<SmtcCmd>> {
    SMTC_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<SmtcCmd>();
        let _ = std::thread::Builder::new()
            .name("frf-win-smtc".into())
            .spawn(move || smtc_worker_loop(rx));
        Mutex::new(tx)
    })
}

#[cfg(windows)]
fn send_smtc_cmd(cmd: SmtcCmd) {
    let tx = ensure_smtc_worker();
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(cmd);
}

pub fn set_smtc_enabled(enabled: bool) {
    SMTC_ENABLED.store(enabled, Ordering::Relaxed);
    #[cfg(windows)]
    {
        send_smtc_cmd(SmtcCmd::SetEnabled(enabled));
        if enabled {
            if let Some(last) = LAST_NOW_PLAYING
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                send_smtc_cmd(SmtcCmd::Update(last));
            }
        }
    }
}

pub fn init_smtc_for_hwnd(hwnd: isize) {
    #[cfg(windows)]
    {
        if hwnd != 0 {
            send_smtc_cmd(SmtcCmd::InitHwnd(hwnd));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

#[cfg(windows)]
mod smtc_win {
    use super::{diff_now_playing, NowPlayingUpdate, SmtcCmd, SMTC_CALLBACKS, SMTC_ENABLED};
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use windows::core::{factory, HSTRING};
    use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
        SystemMediaTransportControls, SystemMediaTransportControlsButton,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    };
    use windows::Storage::Streams::RandomAccessStreamReference;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::{
        ISystemMediaTransportControlsInterop, RoInitialize, RO_INIT_MULTITHREADED,
    };

    const TIMELINE_RESYNC_INTERVAL: Duration = Duration::from_secs(5);

    fn create_smtc(hwnd: isize) -> Option<SystemMediaTransportControls> {
        let interop: ISystemMediaTransportControlsInterop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>().ok()?;
        let smtc: SystemMediaTransportControls = unsafe { interop.GetForWindow(HWND(hwnd)) }.ok()?;

        let btn_handler = TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(|_sender, args| {
            if let Some(args) = args {
                if let Ok(btn) = args.Button() {
                    if let Some(cbs) = SMTC_CALLBACKS.get() {
                        match btn {
                            SystemMediaTransportControlsButton::Play => (cbs.play)(),
                            SystemMediaTransportControlsButton::Pause => (cbs.pause)(),
                            SystemMediaTransportControlsButton::Stop => (cbs.stop)(),
                            SystemMediaTransportControlsButton::Next => (cbs.next)(),
                            SystemMediaTransportControlsButton::Previous => (cbs.previous)(),
                            _ => {}
                        }
                    }
                }
            }
            Ok(())
        });
        let _ = smtc.ButtonPressed(&btn_handler);

        let seek_handler = TypedEventHandler::<
            SystemMediaTransportControls,
            PlaybackPositionChangeRequestedEventArgs,
        >::new(|_sender, args| {
            if let Some(args) = args {
                if let Ok(ts) = args.RequestedPlaybackPosition() {
                    let secs = (ts.Duration as f64 / 10_000_000.0).max(0.0);
                    if let Some(cbs) = SMTC_CALLBACKS.get() {
                        (cbs.seek)(secs);
                    }
                }
            }
            Ok(())
        });
        let _ = smtc.PlaybackPositionChangeRequested(&seek_handler);

        let _ = smtc.SetIsPlayEnabled(true);
        let _ = smtc.SetIsPauseEnabled(true);
        let _ = smtc.SetIsStopEnabled(true);
        let _ = smtc.SetIsNextEnabled(true);
        let _ = smtc.SetIsPreviousEnabled(true);
        Some(smtc)
    }

    fn apply_disabled(smtc: &SystemMediaTransportControls) {
        let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        if let Ok(updater) = smtc.DisplayUpdater() {
            let _ = updater.ClearAll();
            let _ = updater.Update();
        }
        let _ = smtc.SetIsEnabled(false);
    }

    fn apply_metadata(smtc: &SystemMediaTransportControls, info: &NowPlayingUpdate) {
        let Ok(updater) = smtc.DisplayUpdater() else {
            return;
        };
        if !info.has_track() {
            let _ = updater.ClearAll();
            let _ = updater.Update();
            return;
        }
        let _ = updater.SetType(MediaPlaybackType::Music);
        if let Ok(music) = updater.MusicProperties() {
            let _ = music.SetTitle(&HSTRING::from(info.title.as_str()));
            let _ = music.SetArtist(&HSTRING::from(info.artist.as_str()));
            let _ = music.SetAlbumTitle(&HSTRING::from(info.album.as_str()));
        }
        let mut applied_thumb = false;
        if let Some(ref cover) = info.cover_url {
            let u = cover.trim();
            if u.starts_with("https://") || u.starts_with("http://") {
                if let Ok(uri) = Uri::CreateUri(&HSTRING::from(u)) {
                    if let Ok(stream_ref) = RandomAccessStreamReference::CreateFromUri(&uri) {
                        if updater.SetThumbnail(&stream_ref).is_ok() {
                            applied_thumb = true;
                        }
                    }
                }
            }
        }
        if !applied_thumb {
            let _ = updater.SetThumbnail(Option::<&RandomAccessStreamReference>::None);
        }
        let _ = updater.Update();
    }

    fn apply_status(smtc: &SystemMediaTransportControls, info: &NowPlayingUpdate) {
        let status = if !info.has_track() {
            MediaPlaybackStatus::Stopped
        } else if info.playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        };
        let _ = smtc.SetPlaybackStatus(status);
    }

    fn apply_timeline(smtc: &SystemMediaTransportControls, info: &NowPlayingUpdate) {
        if !info.has_track() || !info.duration_secs.is_finite() || info.duration_secs <= 0.0 {
            return;
        }
        let Ok(tl) = SystemMediaTransportControlsTimelineProperties::new() else {
            return;
        };
        let dur_secs = info.duration_secs.max(0.0);
        let pos_secs = if info.elapsed_secs.is_finite() {
            info.elapsed_secs.clamp(0.0, dur_secs)
        } else {
            0.0
        };
        let dur_ticks = (dur_secs * 10_000_000.0) as i64;
        let pos_ticks = (pos_secs * 10_000_000.0) as i64;
        let _ = tl.SetStartTime(TimeSpan { Duration: 0 });
        let _ = tl.SetMinSeekTime(TimeSpan { Duration: 0 });
        let _ = tl.SetEndTime(TimeSpan { Duration: dur_ticks });
        let _ = tl.SetMaxSeekTime(TimeSpan { Duration: dur_ticks });
        let _ = tl.SetPosition(TimeSpan { Duration: pos_ticks });
        let _ = smtc.UpdateTimelineProperties(&tl);
    }

    pub(super) fn worker_loop(rx: mpsc::Receiver<SmtcCmd>) {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }

        let mut enabled = SMTC_ENABLED.load(Ordering::Relaxed);
        let mut smtc: Option<SystemMediaTransportControls> = None;
        let mut latest_info: Option<NowPlayingUpdate> = None;
        let mut published: Option<(NowPlayingUpdate, Instant)> = None;
        let mut last_timeline_sync: Option<Instant> = None;

        while let Ok(first) = rx.recv() {
            let mut batch = vec![first];
            while let Ok(more) = rx.try_recv() {
                batch.push(more);
            }

            let mut force_full_sync = false;
            for cmd in batch {
                match cmd {
                    SmtcCmd::InitHwnd(hwnd) => {
                        if smtc.is_none() {
                            smtc = create_smtc(hwnd);
                            if let Some(ref ctrl) = smtc {
                                if enabled {
                                    let _ = ctrl.SetIsEnabled(true);
                                    force_full_sync = true;
                                } else {
                                    apply_disabled(ctrl);
                                }
                            }
                        }
                    }
                    SmtcCmd::SetEnabled(flag) => {
                        if enabled != flag {
                            enabled = flag;
                            if let Some(ref ctrl) = smtc {
                                if enabled {
                                    let _ = ctrl.SetIsEnabled(true);
                                    let _ = ctrl.SetIsPlayEnabled(true);
                                    let _ = ctrl.SetIsPauseEnabled(true);
                                    let _ = ctrl.SetIsStopEnabled(true);
                                    let _ = ctrl.SetIsNextEnabled(true);
                                    let _ = ctrl.SetIsPreviousEnabled(true);
                                    force_full_sync = true;
                                } else {
                                    apply_disabled(ctrl);
                                    published = None;
                                    last_timeline_sync = None;
                                }
                            }
                        }
                    }
                    SmtcCmd::Update(info) => {
                        latest_info = Some(info);
                    }
                }
            }

            if !enabled {
                continue;
            }
            let Some(ref ctrl) = smtc else {
                continue;
            };
            let Some(ref info) = latest_info else {
                continue;
            };

            let diff = if force_full_sync {
                diff_now_playing(None, 0.0, info)
            } else {
                match published {
                    Some((ref prev, at)) => {
                        diff_now_playing(Some(prev), at.elapsed().as_secs_f64(), info)
                    }
                    None => diff_now_playing(None, 0.0, info),
                }
            };

            let periodic_timeline = info.playing
                && last_timeline_sync
                    .map(|t| t.elapsed() >= TIMELINE_RESYNC_INTERVAL)
                    .unwrap_or(true);

            if diff.metadata_changed {
                apply_metadata(ctrl, info);
            }
            if diff.playback_changed || diff.metadata_changed {
                apply_status(ctrl, info);
            }
            if diff.timeline_changed || diff.metadata_changed || diff.playback_changed || periodic_timeline
            {
                apply_timeline(ctrl, info);
                last_timeline_sync = Some(Instant::now());
            }
            if diff.any() || force_full_sync {
                published = Some((info.clone(), Instant::now()));
            }
        }
    }
}

#[cfg(windows)]
fn smtc_worker_loop(rx: mpsc::Receiver<SmtcCmd>) {
    smtc_win::worker_loop(rx);
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discord_ipc_frame_roundtrip_and_little_endian_header() {
        let payload = br#"{"v":1,"client_id":"1340789123456789012"}"#;
        let encoded = encode_discord_frame(DISCORD_OP_HANDSHAKE, payload);

        assert_eq!(encoded.len(), 8 + payload.len());
        assert_eq!(&encoded[0..4], &0u32.to_le_bytes());
        assert_eq!(&encoded[4..8], &(payload.len() as u32).to_le_bytes());
        assert_eq!(&encoded[8..], payload);

        let (op, decoded, consumed) = decode_discord_frame(&encoded).expect("valid frame");
        assert_eq!(op, DISCORD_OP_HANDSHAKE);
        assert_eq!(decoded, payload);
        assert_eq!(consumed, encoded.len());

        // Stream read/write roundtrip
        let mut wire = Vec::new();
        write_discord_frame(&mut wire, DISCORD_OP_FRAME, br#"{"cmd":"SET_ACTIVITY"}"#)
            .expect("write frame");
        let mut cursor = std::io::Cursor::new(wire);
        let (stream_op, stream_body) = read_discord_frame(&mut cursor).expect("read frame");
        assert_eq!(stream_op, DISCORD_OP_FRAME);
        assert_eq!(stream_body, br#"{"cmd":"SET_ACTIVITY"}"#);
    }

    #[test]
    fn discord_ipc_frame_rejects_truncated_and_oversized() {
        assert!(decode_discord_frame(&[1, 0, 0]).is_err());

        let mut truncated = Vec::new();
        truncated.extend_from_slice(&DISCORD_OP_FRAME.to_le_bytes());
        truncated.extend_from_slice(&50u32.to_le_bytes());
        truncated.extend_from_slice(b"short");
        assert!(decode_discord_frame(&truncated).is_err());

        let mut oversized = Vec::new();
        oversized.extend_from_slice(&DISCORD_OP_FRAME.to_le_bytes());
        oversized.extend_from_slice(&((MAX_DISCORD_FRAME_BYTES as u32) + 1).to_le_bytes());
        assert!(decode_discord_frame(&oversized).is_err());
    }

    #[test]
    fn discord_activity_payload_formats_fields_and_bounds() {
        let info = NowPlayingUpdate {
            title: String::from("X"), // 1-char title should be padded to >= 2 bytes
            artist: String::from("Artist Name"),
            album: String::from("Album Name"),
            cover_url: Some(String::from("https://example.com/cover.jpg")),
            playing: true,
            elapsed_secs: 30.0,
            duration_secs: 200.0,
        };
        let v = build_discord_activity_payload(&info, 4242, 1_700_000_100, "frf-7");
        assert_eq!(v["cmd"], "SET_ACTIVITY");
        assert_eq!(v["args"]["pid"], 4242);
        assert_eq!(v["nonce"], "frf-7");
        assert_eq!(v["args"]["activity"]["type"], 2);
        let details = v["args"]["activity"]["details"].as_str().unwrap();
        assert!(details.len() >= 2 && details.starts_with('X'));
        assert_eq!(v["args"]["activity"]["state"], "by Artist Name · Album Name");
        assert_eq!(v["args"]["activity"]["timestamps"]["start"], 1_700_000_070);
        assert_eq!(v["args"]["activity"]["timestamps"]["end"], 1_700_000_270);
        assert_eq!(
            v["args"]["activity"]["assets"]["large_image"],
            "https://example.com/cover.jpg"
        );

        // Local file paths must NOT be forwarded as Discord large_image URLs, and long UTF-8 truncates cleanly.
        let local_info = NowPlayingUpdate {
            title: "🎵".repeat(50), // 200 UTF-8 bytes
            artist: String::new(),
            album: String::new(),
            cover_url: Some(String::from(r"C:\Users\demo\cover.jpg")),
            playing: true,
            elapsed_secs: 0.0,
            duration_secs: 0.0,
        };
        let v2 = build_discord_activity_payload(&local_info, 1, 1000, "frf-8");
        let d2 = v2["args"]["activity"]["details"].as_str().unwrap();
        assert!(d2.len() <= 128);
        assert!(d2.ends_with('…'));
        assert!(v2["args"]["activity"]["assets"].get("large_image").is_none());
        assert!(v2["args"]["activity"].get("timestamps").is_none());

        let cleared = build_discord_clear_payload(4242, "frf-9");
        assert_eq!(cleared["cmd"], "SET_ACTIVITY");
        assert_eq!(cleared["args"]["pid"], 4242);
        assert!(cleared["args"].get("activity").is_none());
    }

    #[test]
    fn single_instance_ipc_message_and_endpoint_roundtrip() {
        let msg = SingleInstanceMessage {
            token: String::from("frf-999-abc123"),
            show: true,
            paths: vec![
                String::from(r"C:\Users\José\My Music\Track [01] (Live).flac"),
                String::from(r"D:\Albums\日本語\02.mp3"),
            ],
        };
        let wire = serialize_ipc_message(&msg).expect("serialize message");
        assert!(wire.ends_with('\n'));
        let parsed = parse_ipc_message(&wire).expect("parse message");
        assert_eq!(parsed, msg);

        assert!(parse_ipc_message("not-json\n").is_err());
        assert!(parse_ipc_message(r#"{"token":"","show":true,"paths":[]}"#).is_err());

        let ep = IpcEndpoint {
            port: 54321,
            pid: 1234,
            token: String::from("frf-1234-deadbeef"),
        };
        let ep_raw = serialize_ipc_endpoint(&ep).expect("serialize endpoint");
        let ep_parsed = parse_ipc_endpoint(&ep_raw).expect("parse endpoint");
        assert_eq!(ep_parsed, ep);
        assert!(parse_ipc_endpoint(r#"{"port":0,"pid":1,"token":"x"}"#).is_err());
    }

    #[test]
    fn now_playing_update_diffing_handles_ticks_seeks_and_changes() {
        let base = NowPlayingUpdate {
            title: String::from("Nightcall"),
            artist: String::from("Kavinsky"),
            album: String::from("OutRun"),
            cover_url: Some(String::from("https://img.example/1.jpg")),
            playing: true,
            elapsed_secs: 10.0,
            duration_secs: 258.0,
        };

        // Initial update always publishes everything.
        let d0 = diff_now_playing(None, 0.0, &base);
        assert!(d0.metadata_changed && d0.playback_changed && d0.timeline_changed);

        // Normal playback advancement (1.0s audio over 1.0s wall clock) should NOT trigger republish.
        let mut tick = base.clone();
        tick.elapsed_secs = 11.0;
        let d_tick = diff_now_playing(Some(&base), 1.0, &tick);
        assert!(!d_tick.any());

        // Seeking forward by 20s triggers timeline_changed only.
        let mut seeked = base.clone();
        seeked.elapsed_secs = 31.0;
        let d_seek = diff_now_playing(Some(&base), 1.0, &seeked);
        assert!(!d_seek.metadata_changed);
        assert!(!d_seek.playback_changed);
        assert!(d_seek.timeline_changed);

        // Pausing triggers playback_changed.
        let mut paused = base.clone();
        paused.playing = false;
        let d_pause = diff_now_playing(Some(&base), 0.2, &paused);
        assert!(!d_pause.metadata_changed);
        assert!(d_pause.playback_changed);

        // Track change triggers metadata_changed.
        let mut next_track = base.clone();
        next_track.title = String::from("Odd Look");
        let d_track = diff_now_playing(Some(&base), 0.5, &next_track);
        assert!(d_track.metadata_changed);
    }

    #[test]
    fn tray_tooltip_normalization_respects_win32_utf16_limit() {
        assert_eq!(normalize_tray_tooltip("   \n\t "), "FRF Music");
        assert_eq!(
            normalize_tray_tooltip("Song\nTitle  —  Artist"),
            "Song Title — Artist"
        );
        let long_emoji = "🎵".repeat(100); // 200 UTF-16 code units
        let capped = normalize_tray_tooltip(&long_emoji);
        assert!(capped.encode_utf16().count() <= 127);
        assert!(capped.ends_with('…'));
    }

    #[cfg(windows)]
    #[test]
    fn process_memory_usage_reports_positive_values() {
        let (ws_mb, priv_mb) = process_memory_usage_mb().expect("memory info available on Windows");
        assert!(ws_mb > 0.5 && ws_mb < 4096.0, "ws_mb={ws_mb}");
        assert!(priv_mb > 0.1 && priv_mb < 4096.0, "priv_mb={priv_mb}");
    }

    #[test]
    fn render_themed_icon_recolors_badge_and_note_with_transparent_corners() {
        let (rgba, w, h) =
            render_themed_icon_rgba(crate::APP_ICON_PNG, [0, 240, 255], [9, 4, 20])
                .expect("themed icon renders");
        assert_eq!((w, h), (128, 128));
        assert_eq!(rgba.len(), 128 * 128 * 4);
        assert_eq!(rgba[3], 0, "outer corner should stay transparent");

        let mut badge_px = 0usize;
        let mut note_px = 0usize;
        for chunk in rgba.chunks_exact(4) {
            if chunk[3] == 255 {
                if chunk[0] == 0 && chunk[1] == 240 && chunk[2] == 255 {
                    badge_px += 1;
                } else if chunk[0] == 9 && chunk[1] == 4 && chunk[2] == 20 {
                    note_px += 1;
                }
            }
        }
        assert!(badge_px > 10_000, "expected theme badge pixels, got {badge_px}");
        assert!(note_px > 800, "expected theme note pixels, got {note_px}");
    }
}
