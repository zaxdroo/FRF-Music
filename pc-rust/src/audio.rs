use crate::models::EqualizerSettings;
#[cfg(not(target_os = "android"))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{
    CodecType, DecoderOptions, CODEC_TYPE_AAC, CODEC_TYPE_ALAC, CODEC_TYPE_FLAC, CODEC_TYPE_MP1,
    CODEC_TYPE_MP2, CODEC_TYPE_MP3, CODEC_TYPE_NULL, CODEC_TYPE_OPUS, CODEC_TYPE_VORBIS,
};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

const CHUNK_SIZE: u64 = 64 * 1024;
#[cfg(not(target_os = "android"))]
const MAX_CACHED_CHUNKS: usize = 64; // ~4.0 MiB rolling byte cache (~4 min of 128 kbps AAC per deck)
#[cfg(target_os = "android")]
const MAX_CACHED_CHUNKS: usize = 36; // ~2.25 MiB rolling byte cache on mobile
#[cfg(not(target_os = "android"))]
const READ_AHEAD_CHUNKS: u64 = 18; // ~1.125 MiB ahead (~72s of 128 kbps AAC if connection drops)
#[cfg(target_os = "android")]
const READ_AHEAD_CHUNKS: u64 = 10; // ~640 KiB ahead (~40s of 128 kbps AAC on mobile)
#[cfg(not(target_os = "android"))]
const RING_BUFFER_SECS: usize = 5;
#[cfg(target_os = "android")]
const RING_BUFFER_SECS: usize = 4;

fn max_ring_samples_for_rate(out_rate: u32) -> usize {
    (out_rate.max(8000) as usize) * 2 * RING_BUFFER_SECS
}

fn dft_twiddle_table() -> &'static [(f32, f32)] {
    static TABLE: std::sync::OnceLock<Vec<(f32, f32)>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut v = Vec::with_capacity(32 * 64);
        for k in 0..32 {
            let freq = 1.0 + (k as f32) * 0.9;
            for j in 0..64 {
                let ang = std::f32::consts::TAU * freq * (j as f32) / 64.0;
                let (sa, ca) = ang.sin_cos();
                v.push((ca, -sa));
            }
        }
        v
    })
}

#[cfg(windows)]
mod win_rt {
    use std::cell::{Cell, RefCell};

    const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
    const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
    const AVRT_PRIORITY_CRITICAL: i32 = 2;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> isize;
        fn GetProcAddress(h_module: isize, lp_proc_name: *const u8) -> *const core::ffi::c_void;
    }

    type AvSetMmThreadCharsWFn = unsafe extern "system" fn(*const u16, *mut u32) -> isize;
    type AvSetMmThreadPrioFn = unsafe extern "system" fn(isize, i32) -> i32;
    type AvRevertMmThreadCharsFn = unsafe extern "system" fn(isize) -> i32;

    struct MmcssGuard {
        handle: isize,
        revert: Option<AvRevertMmThreadCharsFn>,
    }

    impl Drop for MmcssGuard {
        fn drop(&mut self) {
            if self.handle != 0 {
                if let Some(rev) = self.revert {
                    unsafe {
                        let _ = rev(self.handle);
                    }
                }
            }
        }
    }

    thread_local! {
        static RENDER_BOOSTED: Cell<bool> = const { Cell::new(false) };
        static MMCSS_GUARD: RefCell<Option<MmcssGuard>> = const { RefCell::new(None) };
    }

    /// Boosts the calling audio output callback thread once per OS thread.
    /// Necessary on Windows because `cpal 0.15`'s WASAPI backend passes `GetCurrentThreadId()`
    /// instead of `GetCurrentThread()` to `SetThreadPriority`, silently leaving the audio
    /// callback at normal priority with no MMCSS "Pro Audio" boost.
    pub fn boost_render_thread_once() {
        let already = RENDER_BOOSTED.with(|b| {
            if b.get() {
                true
            } else {
                b.set(true);
                false
            }
        });
        if already {
            return;
        }
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let hmod = LoadLibraryA(b"avrt.dll\0".as_ptr());
            if hmod != 0 {
                let p_set = GetProcAddress(hmod, b"AvSetMmThreadCharacteristicsW\0".as_ptr());
                let p_prio = GetProcAddress(hmod, b"AvSetMmThreadPriority\0".as_ptr());
                let p_rev = GetProcAddress(hmod, b"AvRevertMmThreadCharacteristics\0".as_ptr());
                if !p_set.is_null() {
                    let set_fn: AvSetMmThreadCharsWFn = std::mem::transmute(p_set);
                    let pro_audio: [u16; 10] = [
                        b'P' as u16, b'r' as u16, b'o' as u16, b' ' as u16, b'A' as u16,
                        b'u' as u16, b'd' as u16, b'i' as u16, b'o' as u16, 0,
                    ];
                    let audio: [u16; 6] = [
                        b'A' as u16, b'u' as u16, b'd' as u16, b'i' as u16, b'o' as u16, 0,
                    ];
                    let mut task_idx: u32 = 0;
                    let mut handle = set_fn(pro_audio.as_ptr(), &mut task_idx);
                    if handle == 0 {
                        task_idx = 0;
                        handle = set_fn(audio.as_ptr(), &mut task_idx);
                    }
                    if handle != 0 {
                        if !p_prio.is_null() {
                            let prio_fn: AvSetMmThreadPrioFn = std::mem::transmute(p_prio);
                            let _ = prio_fn(handle, AVRT_PRIORITY_CRITICAL);
                        }
                        let rev_fn: Option<AvRevertMmThreadCharsFn> = if !p_rev.is_null() {
                            Some(std::mem::transmute(p_rev))
                        } else {
                            None
                        };
                        MMCSS_GUARD.with(|g| {
                            *g.borrow_mut() = Some(MmcssGuard {
                                handle,
                                revert: rev_fn,
                            });
                        });
                    }
                }
            }
        }
    }

    pub fn boost_decode_thread(is_preload: bool) {
        if !is_preload {
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
            }
        }
    }
}

struct AbortSignal {
    flag: AtomicBool,
    notify: tokio::sync::Notify,
}

impl AbortSignal {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            flag: AtomicBool::new(false),
            notify: tokio::sync::Notify::new(),
        })
    }

    #[inline]
    fn is_aborted(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }

    fn trigger(&self) {
        self.flag.store(true, Ordering::Relaxed);
        self.notify.notify_waiters();
    }
}

#[derive(Debug, Clone)]
pub enum AudioSource {
    File { path: String },
    Http {
        url: String,
        user_agent: String,
        initial_chunk: Option<Vec<u8>>,
        total_len: Option<u64>,
    },
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    Loaded { track_id: String, duration: f64 },
    Ended { track_id: String },
    Error { track_id: String, message: String },
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct TrackTransition {
    pub from_track_id: String,
    pub to_track_id: String,
    pub duration: f64,
    pub was_crossfade: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioStreamInfo {
    pub codec: String,
    pub sample_rate: u32,
    pub out_rate: u32,
    pub channels: usize,
    pub bitrate_kbps: u32,
    pub bits_per_sample: u32,
    pub byte_len: Option<u64>,
}

impl AudioStreamInfo {
    #[allow(dead_code)]
    pub fn sample_rate_label(hz: u32) -> String {
        if hz == 0 {
            return String::new();
        }
        if hz % 1000 == 0 {
            format!("{} kHz", hz / 1000)
        } else {
            format!("{:.1} kHz", hz as f32 / 1000.0)
        }
    }

    #[allow(dead_code)]
    pub fn compact_badge(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(3);
        if !self.codec.is_empty() {
            if self.bitrate_kbps > 0 {
                parts.push(format!("{} {}k", self.codec, self.bitrate_kbps));
            } else if self.bits_per_sample > 0 {
                parts.push(format!("{} {}-bit", self.codec, self.bits_per_sample));
            } else {
                parts.push(self.codec.clone());
            }
        }
        if self.sample_rate > 0 {
            parts.push(Self::sample_rate_label(self.sample_rate));
        }
        parts.join(" · ")
    }

    #[allow(dead_code)]
    pub fn detail_line(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if !self.codec.is_empty() {
            parts.push(self.codec.clone());
        }
        if self.bitrate_kbps > 0 {
            parts.push(format!("{} kbps", self.bitrate_kbps));
        }
        if self.bits_per_sample > 0 {
            parts.push(format!("{}-bit", self.bits_per_sample));
        }
        if self.sample_rate > 0 {
            if self.out_rate > 0 && self.out_rate != self.sample_rate {
                parts.push(format!(
                    "{} → {}",
                    Self::sample_rate_label(self.sample_rate),
                    Self::sample_rate_label(self.out_rate)
                ));
            } else {
                parts.push(Self::sample_rate_label(self.sample_rate));
            }
        }
        let ch = match self.channels {
            0 => None,
            1 => Some("Mono"),
            2 => Some("Stereo"),
            _ => Some("Multi-ch"),
        };
        if let Some(c) = ch {
            parts.push(c.to_string());
        }
        parts.join(" · ")
    }
}

fn codec_label(codec: CodecType) -> &'static str {
    match codec {
        CODEC_TYPE_AAC => "AAC",
        CODEC_TYPE_MP3 => "MP3",
        CODEC_TYPE_MP2 => "MP2",
        CODEC_TYPE_MP1 => "MP1",
        CODEC_TYPE_FLAC => "FLAC",
        CODEC_TYPE_ALAC => "ALAC",
        CODEC_TYPE_VORBIS => "Vorbis",
        CODEC_TYPE_OPUS => "Opus",
        _ => "PCM",
    }
}

// ---------------------------------------------------------------------------
// Chunked HTTP Byte-Range MediaSource for Symphonia
// ---------------------------------------------------------------------------

struct ChunkCache {
    chunks: HashMap<u64, Vec<u8>>,
    lru: VecDeque<u64>,
    total_len: Option<u64>,
    inflight: HashSet<u64>,
    failed_chunks: HashMap<u64, String>,
}

fn extract_url_host(url: &str) -> &str {
    let rest = url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

fn is_fatal_chunk_auth_err(err: &str) -> bool {
    err.contains("HTTP 401") || err.contains("HTTP 403")
}

fn format_chunk_http_error(status: u16, chunk_idx: u64, start: u64, end: u64, url: &str) -> String {
    let host = extract_url_host(url);
    format!("HTTP {status} (chunk {chunk_idx}, bytes={start}-{end}, host {host})")
}

/// Returns whether `download_range_chunk` should abort retries immediately for this HTTP status
/// and whether the next attempt should force a fresh TCP/TLS connection (`Connection: close`).
fn chunk_http_retry_policy(status: u16, attempt: usize) -> (bool, bool) {
    match status {
        // 403 is deterministic (signature/cliff/expiry); never burn extra requests.
        403 => (true, false),
        // 401 can occasionally be a stale pooled socket or flaky edge POP: retry once on a fresh
        // connection, then fail fast so the player can refresh visitorData/stream URL.
        401 => (attempt >= 1, true),
        _ => (false, true),
    }
}

struct HttpRangeSource {
    client: reqwest::Client,
    runtime: tokio::runtime::Handle,
    url: String,
    user_agent: String,
    cursor: u64,
    shared: Arc<(Mutex<ChunkCache>, Condvar)>,
    abort: Arc<AbortSignal>,
}

async fn download_range_chunk(
    client: &reqwest::Client,
    url: &str,
    ua: &str,
    chunk_idx: u64,
    abort: &AbortSignal,
) -> Result<(Vec<u8>, Option<u64>, bool), String> {
    let start = chunk_idx * CHUNK_SIZE;
    let end = start + CHUNK_SIZE - 1;
    let range_hdr = format!("bytes={start}-{end}");
    let mut last_err = String::new();
    let mut force_close = false;

    for attempt in 0..3 {
        let notified = abort.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if abort.is_aborted() {
            return Err("playback aborted".into());
        }
        if attempt > 0 && force_close {
            // Brief abort-aware yield before retrying on a fresh connection.
            tokio::select! {
                biased;
                _ = &mut notified => return Err("playback aborted".into()),
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
        }

        let mut req = client
            .get(url)
            .header(reqwest::header::USER_AGENT, ua)
            .header(reqwest::header::RANGE, &range_hdr);
        if force_close {
            req = req.header(reqwest::header::CONNECTION, "close");
        }
        let send_fut = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            req.send(),
        );
        let resp = tokio::select! {
            biased;
            _ = &mut notified => return Err("playback aborted".into()),
            res = send_fut => match res {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => {
                    last_err = e.to_string();
                    force_close = true;
                    continue;
                }
                Err(_) => {
                    last_err = "chunk timeout".into();
                    force_close = true;
                    continue;
                }
            }
        };

        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            return Ok((Vec::new(), Some(start), true));
        }
        if !status.is_success() {
            let code = status.as_u16();
            last_err = format_chunk_http_error(code, chunk_idx, start, end, url);
            let (stop_now, next_close) = chunk_http_retry_policy(code, attempt);
            force_close = next_close;
            if stop_now {
                return Err(last_err);
            }
            continue;
        }

        let mut total_len = None;
        if let Some(cr) = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
        {
            if let Some((_, total_str)) = cr.split_once('/') {
                total_len = total_str.trim().parse::<u64>().ok();
            }
        } else if status == reqwest::StatusCode::OK {
            total_len = resp.content_length();
        }

        let bytes = tokio::select! {
            biased;
            _ = &mut notified => return Err("playback aborted".into()),
            res = tokio::time::timeout(std::time::Duration::from_secs(10), resp.bytes()) => match res {
                Ok(Ok(b)) => b.to_vec(),
                Ok(Err(e)) => {
                    last_err = e.to_string();
                    force_close = true;
                    continue;
                }
                Err(_) => {
                    last_err = "chunk body timeout".into();
                    force_close = true;
                    continue;
                }
            }
        };
        if bytes.len() < CHUNK_SIZE as usize && total_len.is_none() {
            total_len = Some(start + bytes.len() as u64);
        }
        return Ok((bytes, total_len, false));
    }

    Err(if last_err.is_empty() {
        "range fetch failed".into()
    } else {
        last_err
    })
}

fn insert_chunk(
    shared: &Arc<(Mutex<ChunkCache>, Condvar)>,
    chunk_idx: u64,
    bytes: Vec<u8>,
    total_len: Option<u64>,
) {
    let (lock, cv) = &**shared;
    {
        let mut g = lock.lock().unwrap();
        if let Some(t) = total_len {
            g.total_len = g.total_len.or(Some(t));
        }
        if !g.chunks.contains_key(&chunk_idx) {
            if g.chunks.len() >= MAX_CACHED_CHUNKS {
                if let Some(oldest) = g.lru.pop_front() {
                    g.chunks.remove(&oldest);
                }
            }
            g.lru.push_back(chunk_idx);
            g.chunks.insert(chunk_idx, bytes);
        }
        g.inflight.remove(&chunk_idx);
    }
    cv.notify_all();
}

impl HttpRangeSource {
    fn open(
        client: reqwest::Client,
        runtime: tokio::runtime::Handle,
        url: String,
        user_agent: String,
        initial_chunk: Option<Vec<u8>>,
        total_len: Option<u64>,
        abort: Arc<AbortSignal>,
    ) -> Result<Self, String> {
        let mut chunks = HashMap::new();
        let mut lru = VecDeque::new();
        let mut seeded_chunks: u64 = 0;
        if let Some(c0) = initial_chunk {
            for (idx, slice) in c0.chunks(CHUNK_SIZE as usize).enumerate() {
                if !slice.is_empty() {
                    let ci = idx as u64;
                    chunks.insert(ci, slice.to_vec());
                    lru.push_back(ci);
                    seeded_chunks = ci + 1;
                }
            }
        }
        let had_initial = seeded_chunks > 0;
        let shared = Arc::new((
            Mutex::new(ChunkCache {
                chunks,
                lru,
                total_len,
                inflight: HashSet::new(),
                failed_chunks: HashMap::new(),
            }),
            Condvar::new(),
        ));
        let src = Self {
            client,
            runtime,
            url,
            user_agent,
            cursor: 0,
            shared,
            abort,
        };
        if !had_initial {
            let _ = src.read_chunk_bytes(0)?;
        }
        // Prefetch the next 2 chunks immediately while Symphonia parses headers, avoiding a
        // sudden cold-open burst against googlevideo edge servers. read() expands smoothly ahead.
        let next_start = seeded_chunks.max(1);
        for offset in 0..2 {
            src.prefetch_ahead(next_start + offset, usize::MAX);
        }
        Ok(src)
    }

    /// Queues a background prefetch for `next_idx` if it isn't cached, inflight, or failed.
    /// Returns `true` when a new background request was spawned.
    fn prefetch_ahead(&self, next_idx: u64, max_inflight: usize) -> bool {
        if self.abort.is_aborted() {
            return false;
        }
        {
            let mut g = self.shared.0.lock().unwrap();
            if let Some(t) = g.total_len {
                if next_idx * CHUNK_SIZE >= t {
                    return false;
                }
            }
            if g.inflight.len() >= max_inflight
                || g.chunks.contains_key(&next_idx)
                || g.failed_chunks.contains_key(&next_idx)
                || !g.inflight.insert(next_idx)
            {
                return false;
            }
        }
        let client = self.client.clone();
        let url = self.url.clone();
        let ua = self.user_agent.clone();
        let shared = self.shared.clone();
        let abort = self.abort.clone();
        self.runtime.spawn(async move {
            match download_range_chunk(&client, &url, &ua, next_idx, &abort).await {
                Ok((bytes, tot, _)) => insert_chunk(&shared, next_idx, bytes, tot),
                Err(err) => {
                    {
                        let mut g = shared.0.lock().unwrap();
                        g.inflight.remove(&next_idx);
                        if is_fatal_chunk_auth_err(&err) && g.failed_chunks.len() < 8 {
                            g.failed_chunks.insert(next_idx, err);
                        }
                    }
                    shared.1.notify_all();
                }
            }
        });
        true
    }

    fn read_chunk_bytes(&self, chunk_idx: u64) -> Result<Vec<u8>, String> {
        // Fast check + Condvar wait if a background prefetch is already fetching this chunk
        {
            let (lock, cv) = &*self.shared;
            let mut g = lock.lock().unwrap();
            loop {
                if let Some(hit) = g.chunks.get(&chunk_idx) {
                    return Ok(hit.clone());
                }
                if let Some(err) = g.failed_chunks.remove(&chunk_idx) {
                    return Err(err);
                }
                if self.abort.is_aborted() {
                    return Err("playback aborted".into());
                }
                if !g.inflight.contains(&chunk_idx) {
                    break;
                }
                let (next_g, _) = cv
                    .wait_timeout(g, std::time::Duration::from_millis(60))
                    .unwrap();
                g = next_g;
            }
        }

        let (bytes, tot, _) = self.runtime.block_on(download_range_chunk(
            &self.client,
            &self.url,
            &self.user_agent,
            chunk_idx,
            &self.abort,
        ))?;
        insert_chunk(&self.shared, chunk_idx, bytes.clone(), tot);
        Ok(bytes)
    }
}

impl Read for HttpRangeSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.abort.is_aborted() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "aborted",
            ));
        }
        if let Some(total) = self.shared.0.lock().unwrap().total_len {
            if self.cursor >= total {
                return Ok(0);
            }
        }
        let chunk_idx = self.cursor / CHUNK_SIZE;
        let offset = (self.cursor % CHUNK_SIZE) as usize;
        let chunk = self
            .read_chunk_bytes(chunk_idx)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        for offset in 1..=4 {
            self.prefetch_ahead(chunk_idx + offset, usize::MAX);
        }
        // Gently fill a deeper offline cushion (up to READ_AHEAD_CHUNKS) without bursting edge servers.
        let mut extra_started = 0usize;
        for offset in 5..=READ_AHEAD_CHUNKS {
            if self.prefetch_ahead(chunk_idx + offset, 6) {
                extra_started += 1;
                if extra_started >= 2 {
                    break;
                }
            }
        }
        if offset >= chunk.len() {
            return Ok(0);
        }
        let n = buf.len().min(chunk.len() - offset);
        buf[..n].copy_from_slice(&chunk[offset..offset + n]);
        self.cursor += n as u64;
        Ok(n)
    }
}

impl Seek for HttpRangeSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(d) => self.cursor as i64 + d,
            SeekFrom::End(d) => {
                let total = self.shared.0.lock().unwrap().total_len.ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::Unsupported, "unknown stream length")
                })?;
                total as i64 + d
            }
        };
        if next < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "negative seek",
            ));
        }
        self.cursor = next as u64;
        Ok(self.cursor)
    }
}

impl MediaSource for HttpRangeSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.shared.0.lock().unwrap().total_len
    }
}

// ---------------------------------------------------------------------------
// 5-Band Parametric Biquad EQ + Bass Boost + Mid/Side Widener + Soft Limiter
// Exact port of src/utils/equalizer.ts so PC & mobile sound identical.
// ---------------------------------------------------------------------------

const EQ_FREQUENCIES: [f64; 5] = [60.0, 230.0, 910.0, 3600.0, 14000.0];
const BASS_SHELF_HZ: f64 = 80.0;
const BASS_DB_PER_STEP: f64 = 1.8;
const WIDEN_PER_STEP: f64 = 0.18;
const LIMIT_KNEE: f32 = 0.8;

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1_l: f64,
    x2_l: f64,
    y1_l: f64,
    y2_l: f64,
    x1_r: f64,
    x2_r: f64,
    y1_r: f64,
    y2_r: f64,
}

impl Biquad {
    fn set_peaking(&mut self, fs: f64, f0: f64, q: f64, db: f64) {
        let a = 10f64.powf(db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * (f0.min(fs * 0.45)) / fs;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    fn set_low_shelf(&mut self, fs: f64, f0: f64, db: f64) {
        let a = 10f64.powf(db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * (f0.min(fs * 0.45)) / fs;
        let cos_w0 = w0.cos();
        let sqrt_a = a.sqrt();
        // S = 1.0 -> alpha = sin(w0)/2 * sqrt(2)
        let alpha = (w0.sin() / 2.0) * std::f64::consts::SQRT_2;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    fn set_high_shelf(&mut self, fs: f64, f0: f64, db: f64) {
        let a = 10f64.powf(db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * (f0.min(fs * 0.45)) / fs;
        let cos_w0 = w0.cos();
        let sqrt_a = a.sqrt();
        let alpha = (w0.sin() / 2.0) * std::f64::consts::SQRT_2;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    #[inline]
    fn process(&mut self, l: f64, r: f64) -> (f64, f64) {
        let mut yl = self.b0 * l + self.b1 * self.x1_l + self.b2 * self.x2_l
            - self.a1 * self.y1_l
            - self.a2 * self.y2_l;
        if !yl.is_finite() || yl.abs() < 1e-18 {
            yl = 0.0;
        }
        self.x2_l = self.x1_l;
        self.x1_l = l;
        self.y2_l = self.y1_l;
        self.y1_l = yl;

        let mut yr = self.b0 * r + self.b1 * self.x1_r + self.b2 * self.x2_r
            - self.a1 * self.y1_r
            - self.a2 * self.y2_r;
        if !yr.is_finite() || yr.abs() < 1e-18 {
            yr = 0.0;
        }
        self.x2_r = self.x1_r;
        self.x1_r = r;
        self.y2_r = self.y1_r;
        self.y1_r = yr;

        (yl, yr)
    }

    fn reset(&mut self) {
        self.x1_l = 0.0;
        self.x2_l = 0.0;
        self.y1_l = 0.0;
        self.y2_l = 0.0;
        self.x1_r = 0.0;
        self.x2_r = 0.0;
        self.y1_r = 0.0;
        self.y2_r = 0.0;
    }
}

struct EqProcessor {
    fs: f64,
    pre_gain: f64,
    bands: [Biquad; 5],
    bass_shelf: Biquad,
    widen_a: f64,
    widen_b: f64,
    enabled: bool,
}

impl EqProcessor {
    fn new(sample_rate: u32) -> Self {
        let mut p = Self {
            fs: sample_rate.max(8000) as f64,
            pre_gain: 1.0,
            bands: [Biquad::default(); 5],
            bass_shelf: Biquad::default(),
            widen_a: 1.0,
            widen_b: 0.0,
            enabled: true,
        };
        p.apply(&EqualizerSettings::default());
        p
    }

    fn set_sample_rate(&mut self, sample_rate: u32, settings: &EqualizerSettings) {
        let new_fs = sample_rate.max(8000) as f64;
        if (self.fs - new_fs).abs() >= 1.0 {
            self.fs = new_fs;
            self.reset_state();
            self.apply(settings);
        }
    }

    fn apply(&mut self, settings: &EqualizerSettings) {
        self.enabled = settings.enabled;
        let mut gains = [0.0f64; 5];
        for (i, g) in gains.iter_mut().enumerate() {
            let v = if settings.enabled {
                *settings.bands.get(i).unwrap_or(&0.0) as f64
            } else {
                0.0
            };
            *g = v.clamp(-15.0, 15.0);
        }
        let bass_db = if settings.enabled {
            (settings.bass_boost as f64).clamp(0.0, 10.0) * BASS_DB_PER_STEP
        } else {
            0.0
        };
        self.bands[0].set_low_shelf(self.fs, EQ_FREQUENCIES[0], gains[0]);
        self.bands[1].set_peaking(self.fs, EQ_FREQUENCIES[1], 1.4, gains[1]);
        self.bands[2].set_peaking(self.fs, EQ_FREQUENCIES[2], 1.4, gains[2]);
        self.bands[3].set_peaking(self.fs, EQ_FREQUENCIES[3], 1.4, gains[3]);
        self.bands[4].set_high_shelf(self.fs, EQ_FREQUENCIES[4], gains[4]);
        self.bass_shelf.set_low_shelf(self.fs, BASS_SHELF_HZ, bass_db);

        let mut max_boost = bass_db.max(0.0);
        for g in gains {
            if g > max_boost {
                max_boost = g;
            }
        }
        self.pre_gain = 10f64.powf(-((max_boost * 0.5).min(9.0)) / 20.0);

        let surround = if settings.enabled {
            (settings.surround as f64).clamp(0.0, 10.0)
        } else {
            0.0
        };
        let k = 1.0 + surround * WIDEN_PER_STEP;
        self.widen_a = (1.0 + k) * 0.5;
        self.widen_b = (1.0 - k) * 0.5;
    }

    fn reset_state(&mut self) {
        for b in &mut self.bands {
            b.reset();
        }
        self.bass_shelf.reset();
    }

    #[inline]
    fn soft_limit(x: f32) -> f32 {
        let a = x.abs();
        if a <= LIMIT_KNEE {
            x
        } else {
            let room = 1.0 - LIMIT_KNEE;
            let y = LIMIT_KNEE + room * ((a - LIMIT_KNEE) / room).tanh();
            if x < 0.0 { -y } else { y }
        }
    }

    #[inline]
    fn process_stereo(&mut self, mut l: f64, mut r: f64) -> (f32, f32) {
        l *= self.pre_gain;
        r *= self.pre_gain;
        for b in &mut self.bands {
            (l, r) = b.process(l, r);
        }
        (l, r) = self.bass_shelf.process(l, r);
        let wl = self.widen_a * l + self.widen_b * r;
        let wr = self.widen_a * r + self.widen_b * l;
        (Self::soft_limit(wl as f32), Self::soft_limit(wr as f32))
    }
}

// ---------------------------------------------------------------------------
// Stereo Balance, Mono Downmix & Normalization Gain Helpers
// ---------------------------------------------------------------------------

#[inline]
fn norm_gain_from_db(gain_db: Option<f32>) -> f32 {
    match gain_db {
        Some(db) => 10f32.powf(((-14.0 - db).clamp(-9.0, 4.0)) / 20.0),
        None => 1.0,
    }
}

/// Smooth cosine attenuation balance law for `balance` in `-1.0..=1.0`.
/// Never boosts above `1.0`, preventing clipping at every setting while keeping
/// unity `(1.0, 1.0)` with a flat C1 tangent at center (`0.0`).
#[inline]
fn stereo_balance_gains(balance: f32) -> (f32, f32) {
    let b = balance.clamp(-1.0, 1.0);
    if b.abs() < 1e-6 {
        (1.0, 1.0)
    } else if b > 0.0 {
        let lg = if b >= 1.0 {
            0.0
        } else {
            (b * std::f32::consts::FRAC_PI_2).cos().max(0.0)
        };
        (lg, 1.0)
    } else {
        let rg = if b <= -1.0 {
            0.0
        } else {
            ((-b) * std::f32::consts::FRAC_PI_2).cos().max(0.0)
        };
        (1.0, rg)
    }
}

#[inline]
fn apply_mono_and_balance(l: f32, r: f32, mono: bool, balance: f32) -> (f32, f32) {
    let (sl, sr) = if mono {
        let m = (l + r) * 0.5;
        (m, m)
    } else {
        (l, r)
    };
    let (gl, gr) = stereo_balance_gains(balance);
    (sl * gl, sr * gr)
}

// ---------------------------------------------------------------------------
// Pitch-Preserving WSOLA (Waveform Similarity Overlap-Add) Time-Stretcher
// ---------------------------------------------------------------------------

const SPEED_BYPASS_EPS: f64 = 0.005;

struct WsolaStretcher {
    win_len: usize,
    hop_s: usize,
    max_seek: usize,
    hann: Vec<f32>,
    input_buf: Vec<f32>, // interleaved stereo frames
    ref_template: Vec<(f32, f32)>,
    next_nominal_pos: f64,
    initialized: bool,
}

impl WsolaStretcher {
    fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8000) as usize;
        // ~40 ms analysis/synthesis window (even), 50% overlap (20 ms synthesis hop)
        let win_len = ((sr * 40) / 1000).clamp(256, 8192) & !1;
        let hop_s = win_len / 2;
        // ~15 ms search radius covers vocal/bass fundamentals down to ~67 Hz
        let max_seek = ((sr * 15) / 1000).clamp(32, 3072);
        // Periodic Hann window: hann[k] + hann[k + hop_s] == 1.0 identically (exact COLA)
        let hann: Vec<f32> = (0..win_len)
            .map(|i| {
                let phase = std::f64::consts::PI * (i as f64) / (win_len as f64);
                let s = phase.sin();
                (s * s) as f32
            })
            .collect();

        Self {
            win_len,
            hop_s,
            max_seek,
            hann,
            input_buf: Vec::with_capacity((win_len + max_seek * 2) * 2),
            ref_template: vec![(0.0, 0.0); hop_s],
            next_nominal_pos: 0.0,
            initialized: false,
        }
    }

    #[inline]
    fn should_bypass(speed: f64) -> bool {
        (speed - 1.0).abs() < SPEED_BYPASS_EPS
    }

    #[inline]
    fn is_active(&self) -> bool {
        self.initialized || !self.input_buf.is_empty()
    }

    fn reset(&mut self) {
        self.input_buf.clear();
        for slot in &mut self.ref_template {
            *slot = (0.0, 0.0);
        }
        self.next_nominal_pos = 0.0;
        self.initialized = false;
    }

    fn try_initialize(&mut self, speed: f64, out: &mut Vec<f32>) {
        let avail = self.input_buf.len() / 2;
        if self.initialized || avail < self.win_len {
            return;
        }
        // Output first synthesis hop untouched for zero onset distortion,
        // and store its natural continuation [hop_s..win_len] as the initial template.
        out.extend_from_slice(&self.input_buf[..self.hop_s * 2]);
        for k in 0..self.hop_s {
            let base = (self.hop_s + k) * 2;
            self.ref_template[k] = (self.input_buf[base], self.input_buf[base + 1]);
        }
        self.next_nominal_pos = (self.hop_s as f64) * speed;
        self.initialized = true;
    }

    /// Two-stage coarse-to-fine normalized cross-correlation on the mono sum so
    /// both stereo channels shift identically (preserving stereo phase coherence).
    fn find_best_offset(&self, nominal: usize, avail_frames: usize) -> usize {
        let max_valid = avail_frames.saturating_sub(self.win_len);
        let clamped_nom = nominal.min(max_valid);
        let search_min = clamped_nom.saturating_sub(self.max_seek);
        let search_max = (clamped_nom + self.max_seek).min(max_valid);
        if search_min >= search_max {
            return clamped_nom;
        }

        let mut ref_energy_coarse = 0.0f64;
        let mut k = 0usize;
        while k < self.hop_s {
            let (rl, rr) = self.ref_template[k];
            let rm = (rl + rr) as f64 * 0.5;
            ref_energy_coarse += rm * rm;
            k += 4;
        }
        if ref_energy_coarse < 1e-10 {
            return clamped_nom;
        }

        let mut best_coarse = clamped_nom;
        let mut best_score = f64::NEG_INFINITY;
        let mut cand = search_min;
        while cand <= search_max {
            let mut dot = 0.0f64;
            let mut cand_energy = 0.0f64;
            let mut i = 0usize;
            while i < self.hop_s {
                let (rl, rr) = self.ref_template[i];
                let rm = (rl + rr) as f64 * 0.5;
                let base = (cand + i) * 2;
                let cm = (self.input_buf[base] + self.input_buf[base + 1]) as f64 * 0.5;
                dot += rm * cm;
                cand_energy += cm * cm;
                i += 4;
            }
            let denom = (ref_energy_coarse * cand_energy).sqrt();
            if denom > 1e-12 {
                let score = dot / denom;
                if score.is_finite() && score > best_score {
                    best_score = score;
                    best_coarse = cand;
                }
            }
            cand += 4;
        }

        let fine_min = best_coarse.saturating_sub(4).max(search_min);
        let fine_max = (best_coarse + 4).min(search_max);
        let mut ref_energy_fine = 0.0f64;
        let mut j = 0usize;
        while j < self.hop_s {
            let (rl, rr) = self.ref_template[j];
            let rm = (rl + rr) as f64 * 0.5;
            ref_energy_fine += rm * rm;
            j += 2;
        }
        if ref_energy_fine < 1e-10 {
            return best_coarse;
        }

        let mut best_fine = best_coarse;
        let mut best_fine_score = f64::NEG_INFINITY;
        for c in fine_min..=fine_max {
            let mut dot = 0.0f64;
            let mut cand_energy = 0.0f64;
            let mut i = 0usize;
            while i < self.hop_s {
                let (rl, rr) = self.ref_template[i];
                let rm = (rl + rr) as f64 * 0.5;
                let base = (c + i) * 2;
                let cm = (self.input_buf[base] + self.input_buf[base + 1]) as f64 * 0.5;
                dot += rm * cm;
                cand_energy += cm * cm;
                i += 2;
            }
            let denom = (ref_energy_fine * cand_energy).sqrt();
            if denom > 1e-12 {
                let score = dot / denom;
                if score.is_finite() && score > best_fine_score {
                    best_fine_score = score;
                    best_fine = c;
                }
            }
        }
        best_fine
    }

    fn emit_overlap_add(&mut self, best_pos: usize, out: &mut Vec<f32>) {
        out.reserve(self.hop_s * 2);
        for k in 0..self.hop_s {
            let w_in = self.hann[k];
            let w_out = self.hann[self.hop_s + k];
            let (rl, rr) = self.ref_template[k];
            let in_base = (best_pos + k) * 2;
            let ol = rl * w_out + self.input_buf[in_base] * w_in;
            let or = rr * w_out + self.input_buf[in_base + 1] * w_in;
            out.push(ol);
            out.push(or);
        }
        for k in 0..self.hop_s {
            let next_base = (best_pos + self.hop_s + k) * 2;
            self.ref_template[k] = (self.input_buf[next_base], self.input_buf[next_base + 1]);
        }
    }

    fn compact_buffer(&mut self) {
        let nom = self.next_nominal_pos.floor() as usize;
        if nom > self.max_seek + self.hop_s {
            let drop_frames = nom - self.max_seek;
            let actual_frames = drop_frames.min(self.input_buf.len() / 2);
            self.input_buf.drain(..actual_frames * 2);
            self.next_nominal_pos -= actual_frames as f64;
        }
    }

    fn process(&mut self, in_stereo: &[f32], speed: f64, out: &mut Vec<f32>) {
        let speed = speed.clamp(0.5, 2.0);
        let usable_len = in_stereo.len() & !1;
        if Self::should_bypass(speed) {
            if self.is_active() {
                self.flush(1.0, out);
            }
            out.extend_from_slice(&in_stereo[..usable_len]);
            return;
        }

        self.input_buf.extend_from_slice(&in_stereo[..usable_len]);
        self.try_initialize(speed, out);

        while self.initialized {
            let avail = self.input_buf.len() / 2;
            let nominal = self.next_nominal_pos.round() as usize;
            if nominal + self.max_seek + self.win_len > avail {
                break;
            }
            let best = self.find_best_offset(nominal, avail);
            self.emit_overlap_add(best, out);
            self.next_nominal_pos += (self.hop_s as f64) * speed;
            self.compact_buffer();
        }
    }

    fn flush(&mut self, speed: f64, out: &mut Vec<f32>) {
        let speed = speed.clamp(0.5, 2.0);
        if !self.initialized {
            if self.input_buf.len() >= self.win_len * 2 {
                self.try_initialize(speed, out);
            } else {
                out.extend_from_slice(&self.input_buf);
                self.reset();
                return;
            }
        }

        while self.initialized {
            let avail = self.input_buf.len() / 2;
            let nominal = self.next_nominal_pos.round() as usize;
            if nominal + self.win_len > avail {
                break;
            }
            let best = self.find_best_offset(nominal, avail);
            self.emit_overlap_add(best, out);
            self.next_nominal_pos += (self.hop_s as f64) * speed;
            self.compact_buffer();
        }

        if self.initialized {
            out.reserve(self.hop_s * 2);
            for k in 0..self.hop_s {
                let w_out = self.hann[self.hop_s + k];
                let (rl, rr) = self.ref_template[k];
                out.push(rl * w_out);
                out.push(rr * w_out);
            }
        }
        self.reset();
    }
}

// ---------------------------------------------------------------------------
// Dual-Deck Ring Buffer, Overlapping Crossfade / Gapless Mixer & AudioEngine
// ---------------------------------------------------------------------------

struct DeckRing {
    deck_id: u64,
    track_id: String,
    samples: VecDeque<f32>, // interleaved stereo frames at out_rate
    eof: bool,
    ready: bool,
    ended_notified: bool,
    underrun_rebuffering: bool,
    fade_in_rem: u32,
    fade_in_total: u32,
    last_raw_l: f32,
    last_raw_r: f32,
    duration_sec: f64,
    pos_us: u64,
    norm_gain: f32,
    stream_info: Option<AudioStreamInfo>,
    abort: Arc<AbortSignal>,
    pending_seek: Arc<Mutex<Option<f64>>>,
}

impl DeckRing {
    fn empty() -> Self {
        Self {
            deck_id: 0,
            track_id: String::new(),
            samples: VecDeque::new(),
            eof: false,
            ready: false,
            ended_notified: true,
            underrun_rebuffering: false,
            fade_in_rem: 0,
            fade_in_total: 0,
            last_raw_l: 0.0,
            last_raw_r: 0.0,
            duration_sec: 0.0,
            pos_us: 0,
            norm_gain: 1.0,
            stream_info: None,
            abort: AbortSignal::new(),
            pending_seek: Arc::new(Mutex::new(None)),
        }
    }

    fn needs_reload(&self) -> bool {
        self.track_id.is_empty()
            || self.ended_notified
            || (self.eof && self.samples.is_empty())
    }

    fn new(
        deck_id: u64,
        track_id: String,
        norm_gain: f32,
        pos_us: u64,
        abort: Arc<AbortSignal>,
        capacity: usize,
    ) -> Self {
        Self {
            deck_id,
            track_id,
            samples: VecDeque::with_capacity(capacity.saturating_add(16384)),
            eof: false,
            ready: false,
            ended_notified: true,
            underrun_rebuffering: false,
            fade_in_rem: 0,
            fade_in_total: 0,
            last_raw_l: 0.0,
            last_raw_r: 0.0,
            duration_sec: 0.0,
            pos_us,
            norm_gain,
            stream_info: None,
            abort,
            pending_seek: Arc::new(Mutex::new(None)),
        }
    }
}

struct FadingDeck {
    deck: DeckRing,
    total_frames: u64,
    elapsed_frames: u64,
}

#[derive(Clone, Default)]
struct MixerMeta {
    active_track_id: String,
    preloaded_track_id: Option<String>,
    stream_info: Option<AudioStreamInfo>,
}

struct EqConfigState {
    settings: EqualizerSettings,
    reset_gen: u64,
}

struct RenderParams {
    out_rate: u32,
    out_channels: usize,
    vol: f32,
    fade: f32,
    speed: f64,
    balance: f32,
    mono: bool,
    crossfade_secs: f32,
    gapless: bool,
}

struct RenderOutcome {
    drained_frames: u64,
    pos_us: u64,
    dur_ms: u64,
    primary_norm_gain: f32,
    need_wake: bool,
    is_crossfading: bool,
    meta_changed: bool,
    promoted_meta: Option<(String, Option<AudioStreamInfo>)>,
    /// Held until `RenderOutcome` drops outside `mixer_pair` so `HeapFree` never runs under lock.
    #[allow(dead_code)]
    retired_primary: Option<DeckRing>,
    /// Held until `RenderOutcome` drops outside `mixer_pair` so `HeapFree` never runs under lock.
    #[allow(dead_code)]
    retired_fading: Option<FadingDeck>,
    events: Vec<AudioEvent>,
}

struct MixerState {
    primary: DeckRing,
    fading_out: Option<FadingDeck>,
    preloaded: Option<DeckRing>,
    pending_transitions: VecDeque<TrackTransition>,
}

impl MixerState {
    fn new() -> Self {
        Self {
            primary: DeckRing::empty(),
            fading_out: None,
            preloaded: None,
            pending_transitions: VecDeque::new(),
        }
    }

    fn abort_all(&mut self) {
        self.primary.abort.trigger();
        if let Some(ref fo) = self.fading_out {
            fo.deck.abort.trigger();
        }
        if let Some(ref pre) = self.preloaded {
            pre.abort.trigger();
        }
    }

    fn find_deck_mut(&mut self, deck_id: u64) -> Option<&mut DeckRing> {
        if self.primary.deck_id == deck_id {
            return Some(&mut self.primary);
        }
        if let Some(ref mut fo) = self.fading_out {
            if fo.deck.deck_id == deck_id {
                return Some(&mut fo.deck);
            }
        }
        if let Some(ref mut pre) = self.preloaded {
            if pre.deck_id == deck_id {
                return Some(pre);
            }
        }
        None
    }

    fn promote_preloaded(
        &mut self,
        crossfade_total_frames: Option<u64>,
        events: &mut Vec<AudioEvent>,
        retired_primary: &mut Option<DeckRing>,
        retired_fading: &mut Option<FadingDeck>,
    ) -> bool {
        let ready = self.preloaded.as_ref().is_some_and(|p| p.ready);
        if !ready {
            return false;
        }
        let Some(mut next_deck) = self.preloaded.take() else {
            return false;
        };
        next_deck.ended_notified = false;
        let from_track_id = self.primary.track_id.clone();
        let to_track_id = next_deck.track_id.clone();
        let to_duration = next_deck.duration_sec;

        if let Some(old_fo) = self.fading_out.take() {
            old_fo.deck.abort.trigger();
            *retired_fading = Some(old_fo);
        }

        let old_primary = std::mem::replace(&mut self.primary, next_deck);
        let was_crossfade = if let Some(total_frames) = crossfade_total_frames {
            self.fading_out = Some(FadingDeck {
                deck: old_primary,
                total_frames: total_frames.max(1),
                elapsed_frames: 0,
            });
            true
        } else {
            old_primary.abort.trigger();
            *retired_primary = Some(old_primary);
            false
        };

        self.pending_transitions.push_back(TrackTransition {
            from_track_id,
            to_track_id: to_track_id.clone(),
            duration: to_duration,
            was_crossfade,
        });
        events.push(AudioEvent::Loaded {
            track_id: to_track_id,
            duration: to_duration,
        });
        true
    }

    /// Mixes raw pre-EQ stereo frames out of the active deck(s) into `raw_stereo`
    /// (`frames_needed * 2`) and sets `active_mask[i] = 1` when frame `i` contains audio.
    /// Does zero EQ math and zero heap deallocations inside the mixer lock.
    fn mix_raw_frames(
        &mut self,
        raw_stereo: &mut [f32],
        active_mask: &mut [u8],
        frames_needed: usize,
        params: &RenderParams,
        low_water_samples: usize,
    ) -> RenderOutcome {
        let out_rate_u = params.out_rate.max(8000);
        let out_rate_f = out_rate_u as f64;
        let fade_in_frames = (out_rate_u / 160).max(32); // ~6 ms click-free resume ramp
        let rebuffer_resume_samples = ((out_rate_u as usize / 6).max(2048)) * 2; // ~167 ms
        let mut total_active_frames = 0u64;
        let mut primary_drained_since_switch = 0u64;
        let mut events = Vec::new();
        let mut retired_primary = None;
        let mut retired_fading = None;
        let mut meta_changed = false;
        let mut promoted_meta = None;

        for frame_idx in 0..frames_needed {
            // 1. Check automatic overlapping crossfade trigger into preloaded Deck B
            if self.fading_out.is_none()
                && params.crossfade_secs >= 0.05
                && !self.primary.track_id.is_empty()
                && self.preloaded.as_ref().is_some_and(|p| p.ready)
            {
                let eff_cf = if self.primary.duration_sec > 0.0 {
                    (params.crossfade_secs as f64).min(self.primary.duration_sec * 0.45)
                } else {
                    params.crossfade_secs as f64
                };
                if eff_cf >= 0.01 {
                    let cur_pos_sec = (self.primary.pos_us as f64 / 1_000_000.0)
                        + (primary_drained_since_switch as f64 * params.speed / out_rate_f);
                    let buffered_wall_sec = (self.primary.samples.len() / 2) as f64 / out_rate_f;
                    let trigger_by_dur = self.primary.duration_sec > 0.5
                        && cur_pos_sec >= 0.1
                        && ((self.primary.duration_sec - cur_pos_sec) / params.speed) <= eff_cf;
                    let trigger_by_eof = self.primary.eof
                        && !self.primary.samples.is_empty()
                        && buffered_wall_sec <= eff_cf;
                    if trigger_by_dur || trigger_by_eof {
                        if primary_drained_since_switch > 0 {
                            let adv = ((primary_drained_since_switch as f64 * params.speed
                                / out_rate_f)
                                * 1_000_000.0)
                                .round() as u64;
                            self.primary.pos_us = self.primary.pos_us.saturating_add(adv);
                        }
                        let actual_fade_secs = if self.primary.eof {
                            buffered_wall_sec.min(eff_cf).max(0.01)
                        } else if self.primary.duration_sec > cur_pos_sec {
                            ((self.primary.duration_sec - cur_pos_sec) / params.speed)
                                .min(eff_cf)
                                .max(0.01)
                        } else {
                            eff_cf
                        };
                        let total_frames =
                            (actual_fade_secs * out_rate_f).round().max(1.0) as u64;
                        if self.promote_preloaded(
                            Some(total_frames),
                            &mut events,
                            &mut retired_primary,
                            &mut retired_fading,
                        ) {
                            primary_drained_since_switch = 0;
                            meta_changed = true;
                            promoted_meta = Some((
                                self.primary.track_id.clone(),
                                self.primary.stream_info.clone(),
                            ));
                        }
                    }
                }
            }

            // 2. Check zero-gap gapless promotion on the exact frame Deck A empties
            if self.primary.eof
                && self.primary.samples.is_empty()
                && (params.gapless || params.crossfade_secs >= 0.05)
                && self.preloaded.as_ref().is_some_and(|p| p.ready)
            {
                if self.promote_preloaded(
                    None,
                    &mut events,
                    &mut retired_primary,
                    &mut retired_fading,
                ) {
                    primary_drained_since_switch = 0;
                    meta_changed = true;
                    promoted_meta = Some((
                        self.primary.track_id.clone(),
                        self.primary.stream_info.clone(),
                    ));
                }
            }

            // 3. Mix active deck(s) into stereo frame
            let mixed: Option<(f32, f32)> = if let Some(ref mut fo) = self.fading_out {
                let t = (fo.elapsed_frames as f32 / fo.total_frames.max(1) as f32).clamp(0.0, 1.0);
                let angle = t * std::f32::consts::FRAC_PI_2;
                let gain_out = angle.cos();
                let gain_in = angle.sin();

                let (la, ra, had_a) = match (
                    fo.deck.samples.pop_front(),
                    fo.deck.samples.pop_front(),
                ) {
                    (Some(l), Some(r)) => (l, r, true),
                    _ => (0.0, 0.0, false),
                };
                let (lb, rb, had_b) = match (
                    self.primary.samples.pop_front(),
                    self.primary.samples.pop_front(),
                ) {
                    (Some(l), Some(r)) => (l, r, true),
                    _ => (0.0, 0.0, false),
                };
                if had_b {
                    primary_drained_since_switch += 1;
                }
                if had_a || had_b {
                    total_active_frames += 1;
                }

                fo.elapsed_frames += 1;
                if fo.deck.eof && fo.deck.samples.is_empty() {
                    fo.deck.abort.trigger();
                }
                let finished_fade = fo.elapsed_frames >= fo.total_frames;
                let mix_l = la * fo.deck.norm_gain * gain_out
                    + lb * self.primary.norm_gain * gain_in;
                let mix_r = ra * fo.deck.norm_gain * gain_out
                    + rb * self.primary.norm_gain * gain_in;
                if finished_fade {
                    fo.deck.abort.trigger();
                    if let Some(done_fo) = self.fading_out.take() {
                        retired_fading = Some(done_fo);
                    }
                }
                if had_a || had_b {
                    self.primary.last_raw_l = mix_l;
                    self.primary.last_raw_r = mix_r;
                    Some((mix_l, mix_r))
                } else {
                    self.primary.last_raw_l = 0.0;
                    self.primary.last_raw_r = 0.0;
                    None
                }
            } else {
                if self.primary.underrun_rebuffering {
                    if self.primary.eof || self.primary.samples.len() >= rebuffer_resume_samples {
                        self.primary.underrun_rebuffering = false;
                        self.primary.fade_in_rem = fade_in_frames;
                        self.primary.fade_in_total = fade_in_frames;
                    }
                }
                if !self.primary.underrun_rebuffering {
                    if let (Some(mut l), Some(mut r)) = (
                        self.primary.samples.pop_front(),
                        self.primary.samples.pop_front(),
                    ) {
                        primary_drained_since_switch += 1;
                        total_active_frames += 1;
                        if self.primary.fade_in_rem > 0 {
                            let done = self
                                .primary
                                .fade_in_total
                                .saturating_sub(self.primary.fade_in_rem)
                                .saturating_add(1);
                            let ramp =
                                (done as f32 / self.primary.fade_in_total.max(1) as f32).clamp(0.0, 1.0);
                            l *= ramp;
                            r *= ramp;
                            self.primary.fade_in_rem -= 1;
                        }
                        let sl = l * self.primary.norm_gain;
                        let sr = r * self.primary.norm_gain;
                        self.primary.last_raw_l = sl;
                        self.primary.last_raw_r = sr;
                        Some((sl, sr))
                    } else {
                        if !self.primary.eof
                            && self.primary.ready
                            && !self.primary.track_id.is_empty()
                        {
                            // Mid-stream starvation under system lag: hold until ~167ms accumulates
                            // instead of sputtering on dribbled single packets.
                            self.primary.underrun_rebuffering = true;
                        }
                        if self.primary.last_raw_l.abs() > 1e-4
                            || self.primary.last_raw_r.abs() > 1e-4
                        {
                            self.primary.last_raw_l *= 0.90;
                            self.primary.last_raw_r *= 0.90;
                            Some((self.primary.last_raw_l, self.primary.last_raw_r))
                        } else {
                            self.primary.last_raw_l = 0.0;
                            self.primary.last_raw_r = 0.0;
                            None
                        }
                    }
                } else if self.primary.last_raw_l.abs() > 1e-4
                    || self.primary.last_raw_r.abs() > 1e-4
                {
                    self.primary.last_raw_l *= 0.90;
                    self.primary.last_raw_r *= 0.90;
                    Some((self.primary.last_raw_l, self.primary.last_raw_r))
                } else {
                    self.primary.last_raw_l = 0.0;
                    self.primary.last_raw_r = 0.0;
                    None
                }
            };

            let raw_base = frame_idx * 2;
            if let Some((mix_l, mix_r)) = mixed {
                raw_stereo[raw_base] = mix_l;
                raw_stereo[raw_base + 1] = mix_r;
                active_mask[frame_idx] = 1;
            } else {
                raw_stereo[raw_base] = 0.0;
                raw_stereo[raw_base + 1] = 0.0;
                active_mask[frame_idx] = 0;
            }
        }

        if primary_drained_since_switch > 0 {
            let advance_us =
                ((primary_drained_since_switch as f64 * params.speed / out_rate_f) * 1_000_000.0)
                    .round() as u64;
            self.primary.pos_us = self.primary.pos_us.saturating_add(advance_us);
        }

        if self.primary.eof
            && self.primary.samples.is_empty()
            && !self.primary.ended_notified
            && !self.primary.track_id.is_empty()
        {
            let can_gapless = (params.gapless || params.crossfade_secs >= 0.05)
                && self.preloaded.as_ref().is_some_and(|p| p.ready);
            if !can_gapless {
                self.primary.ended_notified = true;
                events.push(AudioEvent::Ended {
                    track_id: self.primary.track_id.clone(),
                });
            }
        }

        let need_wake = (!self.primary.track_id.is_empty()
            && !self.primary.eof
            && self.primary.samples.len() < low_water_samples)
            || self
                .fading_out
                .as_ref()
                .is_some_and(|f| !f.deck.eof && f.deck.samples.len() < low_water_samples)
            || self
                .preloaded
                .as_ref()
                .is_some_and(|p| !p.eof && p.samples.len() < low_water_samples);

        RenderOutcome {
            drained_frames: total_active_frames,
            pos_us: self.primary.pos_us,
            dur_ms: (self.primary.duration_sec * 1000.0) as u64,
            primary_norm_gain: self.primary.norm_gain,
            need_wake,
            is_crossfading: self.fading_out.is_some(),
            meta_changed,
            promoted_meta,
            retired_primary,
            retired_fading,
            events,
        }
    }

    #[cfg(test)]
    fn render_frames(
        &mut self,
        data: &mut [f32],
        eq: &mut EqProcessor,
        params: &RenderParams,
    ) -> RenderOutcome {
        let out_channels = params.out_channels.max(1);
        let frames_needed = data.len() / out_channels;
        let mut raw_stereo = vec![0.0f32; frames_needed * 2];
        let mut active_mask = vec![0u8; frames_needed];
        let outcome = self.mix_raw_frames(
            &mut raw_stereo,
            &mut active_mask,
            frames_needed,
            params,
            usize::MAX,
        );
        let mut last_post = (0.0f32, 0.0f32);
        apply_post_fx(
            data,
            &raw_stereo,
            &active_mask,
            frames_needed,
            eq,
            params,
            &mut last_post,
        );
        outcome
    }
}

#[inline]
fn apply_post_fx(
    data: &mut [f32],
    raw_stereo: &[f32],
    active_mask: &[u8],
    frames_needed: usize,
    eq: &mut EqProcessor,
    params: &RenderParams,
    last_post: &mut (f32, f32),
) {
    let out_channels = params.out_channels;
    for frame_idx in 0..frames_needed {
        let base = frame_idx * out_channels;
        if active_mask[frame_idx] != 0 {
            let raw_base = frame_idx * 2;
            let (pl, pr) =
                eq.process_stereo(raw_stereo[raw_base] as f64, raw_stereo[raw_base + 1] as f64);
            let (bl, br) = apply_mono_and_balance(pl, pr, params.mono, params.balance);
            let ol = (bl * params.vol * params.fade).clamp(-1.0, 1.0);
            let or = (br * params.vol * params.fade).clamp(-1.0, 1.0);
            *last_post = (ol, or);
            match out_channels {
                0 => {}
                1 => data[base] = (ol + or) * 0.5,
                _ => {
                    data[base] = ol;
                    data[base + 1] = or;
                    for ch in 2..out_channels {
                        data[base + ch] = 0.0;
                    }
                }
            }
        } else {
            *last_post = (0.0, 0.0);
            for ch in 0..out_channels {
                data[base + ch] = 0.0;
            }
        }
    }
}

#[inline]
fn try_lock_mixer<'a>(
    lock: &'a Mutex<MixerState>,
) -> Option<std::sync::MutexGuard<'a, MixerState>> {
    if let Ok(g) = lock.try_lock() {
        return Some(g);
    }
    for _ in 0..96 {
        std::hint::spin_loop();
        if let Ok(g) = lock.try_lock() {
            return Some(g);
        }
    }
    None
}

#[inline]
fn write_soft_fadeout_silence(
    data: &mut [f32],
    frames_needed: usize,
    out_channels: usize,
    last_post: &mut (f32, f32),
) {
    for frame_idx in 0..frames_needed {
        last_post.0 *= 0.90;
        last_post.1 *= 0.90;
        if last_post.0.abs() < 1e-4 {
            last_post.0 = 0.0;
        }
        if last_post.1.abs() < 1e-4 {
            last_post.1 = 0.0;
        }
        let base = frame_idx * out_channels;
        match out_channels {
            0 => {}
            1 => data[base] = (last_post.0 + last_post.1) * 0.5,
            _ => {
                data[base] = last_post.0;
                data[base + 1] = last_post.1;
                for ch in 2..out_channels {
                    data[base + ch] = 0.0;
                }
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
enum DesktopStreamCmd {
    Reopen,
    Shutdown,
}

struct CallbackRuntime {
    eq: EqProcessor,
    seen_eq_ver: u64,
    seen_reset_gen: u64,
    last_post: (f32, f32),
    raw_scratch: Vec<f32>,
    mask_scratch: Vec<u8>,
}

impl CallbackRuntime {
    fn new(out_rate: u32, initial_eq: &EqualizerSettings) -> Self {
        let mut eq = EqProcessor::new(out_rate);
        eq.apply(initial_eq);
        Self {
            eq,
            seen_eq_ver: 0,
            seen_reset_gen: 0,
            last_post: (0.0, 0.0),
            raw_scratch: vec![0.0; 8192 * 2],
            mask_scratch: vec![0; 8192],
        }
    }
}

#[cfg(not(target_os = "android"))]
fn open_desktop_cpal_stream(
    render_fn: &Arc<dyn Fn(&mut [f32], u32, usize) + Send + Sync>,
    ctrl_tx: &mpsc::Sender<DesktopStreamCmd>,
) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "No audio output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("Audio config error: {e}"))?;
    let out_rate = supported.sample_rate().0;
    let out_channels = supported.channels() as usize;
    let sample_format = supported.sample_format();

    let default_cfg: cpal::StreamConfig = supported.clone().into();
    let mut preferred_cfg = default_cfg.clone();
    if let cpal::SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
        let lo = min.max(1);
        let hi = max.max(lo);
        // ~85ms shared WASAPI buffer absorbs heavy OS/CPU stalls instead of ~10ms default.
        let target_frames = ((out_rate as u64 * 85) / 1000).max(1024) as u32;
        preferred_cfg.buffer_size = cpal::BufferSize::Fixed(target_frames.clamp(lo, hi));
    }

    let try_build_with_cfg = |cfg: &cpal::StreamConfig| -> Result<cpal::Stream, String> {
        let reopen_sent = Arc::new(AtomicBool::new(false));
        let tx_err = ctrl_tx.clone();
        let flag_err = reopen_sent.clone();
        let make_err_cb = move |err: cpal::StreamError| {
            eprintln!("[audio] output stream error (scheduling reopen): {err}");
            if !flag_err.swap(true, Ordering::AcqRel) {
                let _ = tx_err.send(DesktopStreamCmd::Reopen);
            }
        };

        let rcb = render_fn.clone();
        let stream = match sample_format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                cfg,
                move |data: &mut [f32], _| {
                    rcb(data, out_rate, out_channels);
                },
                make_err_cb,
                None,
            ),
            cpal::SampleFormat::I16 => {
                let mut fbuf = Vec::new();
                device.build_output_stream(
                    cfg,
                    move |data: &mut [i16], _| {
                        if fbuf.len() < data.len() {
                            fbuf.resize(data.len(), 0.0);
                        }
                        let slice = &mut fbuf[..data.len()];
                        rcb(slice, out_rate, out_channels);
                        for (dst, &s) in data.iter_mut().zip(slice.iter()) {
                            *dst = (s.clamp(-1.0, 1.0) * (i16::MAX as f32)).round() as i16;
                        }
                    },
                    make_err_cb,
                    None,
                )
            }
            cpal::SampleFormat::I32 => {
                let mut fbuf = Vec::new();
                device.build_output_stream(
                    cfg,
                    move |data: &mut [i32], _| {
                        if fbuf.len() < data.len() {
                            fbuf.resize(data.len(), 0.0);
                        }
                        let slice = &mut fbuf[..data.len()];
                        rcb(slice, out_rate, out_channels);
                        for (dst, &s) in data.iter_mut().zip(slice.iter()) {
                            *dst = ((s.clamp(-1.0, 1.0) as f64) * (i32::MAX as f64)).round() as i32;
                        }
                    },
                    make_err_cb,
                    None,
                )
            }
            cpal::SampleFormat::U16 => {
                let mut fbuf = Vec::new();
                device.build_output_stream(
                    cfg,
                    move |data: &mut [u16], _| {
                        if fbuf.len() < data.len() {
                            fbuf.resize(data.len(), 0.0);
                        }
                        let slice = &mut fbuf[..data.len()];
                        rcb(slice, out_rate, out_channels);
                        for (dst, &s) in data.iter_mut().zip(slice.iter()) {
                            *dst = ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * (u16::MAX as f32))
                                .round() as u16;
                        }
                    },
                    make_err_cb,
                    None,
                )
            }
            _ => device.build_output_stream(
                cfg,
                move |data: &mut [f32], _| {
                    rcb(data, out_rate, out_channels);
                },
                make_err_cb,
                None,
            ),
        }
        .map_err(|e| format!("Failed to start audio stream: {e}"))?;

        stream
            .play()
            .map_err(|e| format!("Failed to play audio stream: {e}"))?;
        Ok(stream)
    };

    let stream = match try_build_with_cfg(&preferred_cfg) {
        Ok(s) => s,
        Err(first_err) => {
            if matches!(preferred_cfg.buffer_size, cpal::BufferSize::Fixed(_)) {
                try_build_with_cfg(&default_cfg)?
            } else {
                return Err(first_err);
            }
        }
    };

    Ok((stream, out_rate))
}

pub struct AudioEngine {
    http_client: reqwest::Client,
    runtime: tokio::runtime::Handle,
    out_rate: Arc<AtomicU32>,
    max_ring_samples: usize,
    mixer_pair: Arc<(Mutex<MixerState>, Arc<Condvar>)>,
    meta: Arc<Mutex<MixerMeta>>,
    is_crossfading_flag: Arc<AtomicBool>,
    eq_cfg: Arc<(AtomicU64, Mutex<EqConfigState>)>,
    event_tx: tokio::sync::mpsc::UnboundedSender<AudioEvent>,
    next_deck_id: AtomicU64,
    paused: Arc<AtomicBool>,
    volume_bits: Arc<AtomicU32>,
    speed_bits: Arc<AtomicU32>,
    gain_bits: Arc<AtomicU32>,
    fade_bits: Arc<AtomicU32>,
    #[allow(dead_code)]
    preserve_pitch: Arc<AtomicBool>,
    #[allow(dead_code)]
    balance_bits: Arc<AtomicU32>,
    #[allow(dead_code)]
    mono: Arc<AtomicBool>,
    #[allow(dead_code)]
    crossfade_bits: Arc<AtomicU32>,
    #[allow(dead_code)]
    gapless: Arc<AtomicBool>,
    pos_ms: Arc<AtomicU64>,
    dur_ms: Arc<AtomicU64>,
    spectrum_bits: Arc<[AtomicU32; 32]>,
    wave_bits: Arc<[AtomicU32; 32]>,
    #[allow(dead_code)]
    shutdown_tx: Mutex<Option<mpsc::Sender<()>>>,
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.mixer_pair;
            if let Ok(mut m) = lock.lock() {
                m.abort_all();
                cv.notify_all();
            }
        }
        if let Ok(mut tx) = self.shutdown_tx.lock() {
            let _ = tx.take();
        }
    }
}

impl AudioEngine {
    pub fn start(
        http_client: reqwest::Client,
        runtime: tokio::runtime::Handle,
        initial_eq: EqualizerSettings,
        event_tx: tokio::sync::mpsc::UnboundedSender<AudioEvent>,
    ) -> Result<Arc<Self>, String> {
        let paused = Arc::new(AtomicBool::new(true));
        let volume_bits = Arc::new(AtomicU32::new(0.85f32.to_bits()));
        let speed_bits = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let gain_bits = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let fade_bits = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let preserve_pitch = Arc::new(AtomicBool::new(true));
        let balance_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let mono = Arc::new(AtomicBool::new(false));
        let crossfade_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let gapless = Arc::new(AtomicBool::new(true));
        let pos_ms = Arc::new(AtomicU64::new(0));
        let dur_ms = Arc::new(AtomicU64::new(0));
        let spectrum_bits: Arc<[AtomicU32; 32]> =
            Arc::new(std::array::from_fn(|_| AtomicU32::new(0)));
        let wave_bits: Arc<[AtomicU32; 32]> =
            Arc::new(std::array::from_fn(|_| AtomicU32::new(0)));
        let ring_wake = Arc::new(Condvar::new());
        let mixer_pair = Arc::new((Mutex::new(MixerState::new()), ring_wake));
        let meta = Arc::new(Mutex::new(MixerMeta::default()));
        let is_crossfading_flag = Arc::new(AtomicBool::new(false));
        let eq_cfg = Arc::new((
            AtomicU64::new(1),
            Mutex::new(EqConfigState {
                settings: initial_eq.clone(),
                reset_gen: 0,
            }),
        ));
        let out_rate_atomic = Arc::new(AtomicU32::new(48000));

        let (shutdown_tx, shutdown_rx) = mpsc::channel::<()>();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(u32, usize), String>>(1);

        let c_paused = paused.clone();
        let c_vol = volume_bits.clone();
        let c_gain = gain_bits.clone();
        let c_fade = fade_bits.clone();
        let c_speed = speed_bits.clone();
        let c_balance = balance_bits.clone();
        let c_mono = mono.clone();
        let c_cf = crossfade_bits.clone();
        let c_gapless = gapless.clone();
        let c_pos = pos_ms.clone();
        let c_dur = dur_ms.clone();
        let c_spec = spectrum_bits.clone();
        let c_wave = wave_bits.clone();
        let c_mixer = mixer_pair.clone();
        let c_meta = meta.clone();
        let c_cf_flag = is_crossfading_flag.clone();
        let c_eq_cfg = eq_cfg.clone();
        let c_ev = event_tx.clone();
        let c_out_rate = out_rate_atomic.clone();
        let cb_rt = Arc::new(Mutex::new(CallbackRuntime::new(48000, &initial_eq)));
        let c_cb_rt = cb_rt.clone();

        let render_fn: Arc<dyn Fn(&mut [f32], u32, usize) + Send + Sync> =
            Arc::new(move |data: &mut [f32], out_rate: u32, out_channels: usize| {
                #[cfg(windows)]
                win_rt::boost_render_thread_once();

                let Ok(mut rt) = c_cb_rt.try_lock() else {
                    data.fill(0.0);
                    return;
                };

                if c_paused.load(Ordering::Relaxed) {
                    rt.last_post = (0.0, 0.0);
                    data.fill(0.0);
                    return;
                }

                let target_eq_ver = c_eq_cfg.0.load(Ordering::Acquire);
                if target_eq_ver != rt.seen_eq_ver || (rt.eq.fs - out_rate.max(8000) as f64).abs() >= 1.0 {
                    if let Ok(cfg) = c_eq_cfg.1.try_lock() {
                        if (rt.eq.fs - out_rate.max(8000) as f64).abs() >= 1.0 {
                            rt.eq.set_sample_rate(out_rate, &cfg.settings);
                        } else {
                            rt.eq.apply(&cfg.settings);
                        }
                        if cfg.reset_gen != rt.seen_reset_gen {
                            rt.eq.reset_state();
                            rt.seen_reset_gen = cfg.reset_gen;
                        }
                        rt.seen_eq_ver = target_eq_ver;
                    }
                }

                let params = RenderParams {
                    out_rate,
                    out_channels,
                    vol: f32::from_bits(c_vol.load(Ordering::Relaxed)).clamp(0.0, 1.5),
                    fade: f32::from_bits(c_fade.load(Ordering::Relaxed)).clamp(0.0, 1.0),
                    speed: f32::from_bits(c_speed.load(Ordering::Relaxed)).clamp(0.5, 2.0) as f64,
                    balance: f32::from_bits(c_balance.load(Ordering::Relaxed)).clamp(-1.0, 1.0),
                    mono: c_mono.load(Ordering::Relaxed),
                    crossfade_secs: f32::from_bits(c_cf.load(Ordering::Relaxed)).clamp(0.0, 12.0),
                    gapless: c_gapless.load(Ordering::Relaxed),
                };
                let frames_needed = data.len() / out_channels.max(1);
                if frames_needed == 0 {
                    return;
                }
                if rt.raw_scratch.len() < frames_needed * 2 {
                    rt.raw_scratch.resize(frames_needed * 2, 0.0);
                }
                if rt.mask_scratch.len() < frames_needed {
                    rt.mask_scratch.resize(frames_needed, 0);
                }
                let max_ring = max_ring_samples_for_rate(out_rate);
                let low_water = (max_ring * 3) / 4;

                let (raw_buf, mask_buf) = {
                    let rt_mut = &mut *rt;
                    (&mut rt_mut.raw_scratch, &mut rt_mut.mask_scratch)
                };

                let mut outcome = {
                    let (lock, cv) = &*c_mixer;
                    let Some(mut mixer_guard) = try_lock_mixer(lock) else {
                        let mut lp = rt.last_post;
                        write_soft_fadeout_silence(data, frames_needed, out_channels, &mut lp);
                        rt.last_post = lp;
                        return;
                    };
                    let res = mixer_guard.mix_raw_frames(
                        &mut raw_buf[..frames_needed * 2],
                        &mut mask_buf[..frames_needed],
                        frames_needed,
                        &params,
                        low_water,
                    );
                    let need_wake = res.need_wake;
                    drop(mixer_guard);
                    if need_wake {
                        cv.notify_all();
                    }
                    res
                };

                c_cf_flag.store(outcome.is_crossfading, Ordering::Relaxed);
                if outcome.meta_changed {
                    if let Some((ref tid, ref sinfo)) = outcome.promoted_meta {
                        if let Ok(mut mg) = c_meta.try_lock() {
                            mg.active_track_id = tid.clone();
                            mg.preloaded_track_id = None;
                            mg.stream_info = sinfo.clone();
                        }
                    }
                }

                let rt_mut = &mut *rt;
                apply_post_fx(
                    data,
                    &rt_mut.raw_scratch[..frames_needed * 2],
                    &rt_mut.mask_scratch[..frames_needed],
                    frames_needed,
                    &mut rt_mut.eq,
                    &params,
                    &mut rt_mut.last_post,
                );

                if outcome.drained_frames > 0 {
                    c_pos.store(outcome.pos_us, Ordering::Relaxed);
                    if outcome.dur_ms > 0 {
                        c_dur.store(outcome.dur_ms, Ordering::Relaxed);
                    }
                    c_gain.store(outcome.primary_norm_gain.to_bits(), Ordering::Relaxed);

                    // Lightweight lock-free visualizer capture (zero heap allocations, precomputed DFT table).
                    let stride = (frames_needed / 64).max(1);
                    let mut mono_buf = [0.0f32; 64];
                    let mut n = 0usize;
                    let mut idx = 0usize;
                    while idx < frames_needed && n < 64 {
                        let base = idx * out_channels;
                        let s = if out_channels >= 2 {
                            (data[base] + data[base + 1]) * 0.5
                        } else if out_channels == 1 {
                            data[base]
                        } else {
                            0.0
                        };
                        mono_buf[n] = s;
                        n += 1;
                        idx += stride;
                    }
                    for i in 0..32 {
                        let wv = mono_buf[(i * n / 32).min(63)];
                        c_wave[i].store(wv.to_bits(), Ordering::Relaxed);
                    }
                    if n == 64 {
                        let tw = dft_twiddle_table();
                        for k in 0..32 {
                            let row = &tw[k * 64..(k + 1) * 64];
                            let mut re = 0.0f32;
                            let mut im = 0.0f32;
                            for (&x, &(ca, neg_sa)) in mono_buf.iter().zip(row.iter()) {
                                re += x * ca;
                                im += x * neg_sa;
                            }
                            let mag =
                                ((re * re + im * im).sqrt() / (64.0 * 0.35)).clamp(0.0, 1.0);
                            c_spec[k].store(mag.to_bits(), Ordering::Relaxed);
                        }
                    } else if n >= 16 {
                        for k in 0..32 {
                            let freq = 1.0 + (k as f32) * 0.9;
                            let mut re = 0.0f32;
                            let mut im = 0.0f32;
                            for (j, &x) in mono_buf[..n].iter().enumerate() {
                                let ang = std::f32::consts::TAU * freq * (j as f32) / (n as f32);
                                let (sa, ca) = ang.sin_cos();
                                re += x * ca;
                                im -= x * sa;
                            }
                            let mag = ((re * re + im * im).sqrt() / (n as f32 * 0.35))
                                .clamp(0.0, 1.0);
                            c_spec[k].store(mag.to_bits(), Ordering::Relaxed);
                        }
                    }
                } else {
                    for i in 0..32 {
                        c_spec[i].store(0, Ordering::Relaxed);
                        c_wave[i].store(0, Ordering::Relaxed);
                    }
                }

                for ev in outcome.events.drain(..) {
                    let _ = c_ev.send(ev);
                }
                // `outcome` (along with any retired decks) is safely dropped outside `c_mixer` here.
            });

        let c_mixer_mgr = mixer_pair.clone();
        std::thread::Builder::new()
            .name("frf-audio-stream".into())
            .spawn(move || {
                #[cfg(not(target_os = "android"))]
                {
                    let (ctrl_tx, ctrl_rx) = mpsc::channel::<DesktopStreamCmd>();
                    let ctrl_tx_sd = ctrl_tx.clone();
                    std::thread::Builder::new()
                        .name("frf-audio-shutdown".into())
                        .spawn(move || {
                            let _ = shutdown_rx.recv();
                            let _ = ctrl_tx_sd.send(DesktopStreamCmd::Shutdown);
                        })
                        .ok();

                    let (mut stream, mut active_rate) =
                        match open_desktop_cpal_stream(&render_fn, &ctrl_tx) {
                            Ok(pair) => pair,
                            Err(e) => {
                                let _ = init_tx.send(Err(e));
                                return;
                            }
                        };

                    c_out_rate.store(active_rate, Ordering::Relaxed);
                    if let Ok(mut rt) = cb_rt.lock() {
                        rt.eq.set_sample_rate(active_rate, &initial_eq);
                    }
                    let max_ring_samples = max_ring_samples_for_rate(active_rate);
                    let _ = init_tx.send(Ok((active_rate, max_ring_samples)));

                    loop {
                        match ctrl_rx.recv() {
                            Ok(DesktopStreamCmd::Reopen) => {
                                drop(stream);
                                while ctrl_rx.try_recv().is_ok() {}
                                std::thread::sleep(std::time::Duration::from_millis(160));
                                let mut attempt = 0u32;
                                stream = loop {
                                    if matches!(
                                        ctrl_rx.try_recv(),
                                        Ok(DesktopStreamCmd::Shutdown)
                                            | Err(mpsc::TryRecvError::Disconnected)
                                    ) {
                                        return;
                                    }
                                    match open_desktop_cpal_stream(&render_fn, &ctrl_tx) {
                                        Ok((new_stream, new_rate)) => {
                                            if new_rate != active_rate {
                                                active_rate = new_rate;
                                                c_out_rate.store(new_rate, Ordering::Relaxed);
                                                let (lock, cv) = &*c_mixer_mgr;
                                                let mut m = lock.lock().unwrap();
                                                if !m.primary.track_id.is_empty() {
                                                    let cur_sec = m.primary.pos_us as f64
                                                        / 1_000_000.0;
                                                    *m.primary.pending_seek.lock().unwrap() =
                                                        Some(cur_sec);
                                                    m.primary.samples.clear();
                                                    m.primary.eof = false;
                                                    m.primary.ended_notified = false;
                                                    m.primary.ready = false;
                                                    m.primary.underrun_rebuffering = false;
                                                }
                                                cv.notify_all();
                                            }
                                            break new_stream;
                                        }
                                        Err(e) => {
                                            if attempt == 0 || attempt % 8 == 0 {
                                                eprintln!("[audio] reopen attempt {attempt} failed: {e}");
                                            }
                                            attempt = attempt.saturating_add(1);
                                            let wait_ms = if attempt < 6 { 250 } else { 750 };
                                            std::thread::sleep(
                                                std::time::Duration::from_millis(wait_ms),
                                            );
                                        }
                                    }
                                };
                            }
                            Ok(DesktopStreamCmd::Shutdown) | Err(_) => {
                                drop(stream);
                                break;
                            }
                        }
                    }
                }

                #[cfg(target_os = "android")]
                {
                    let _ = &c_mixer_mgr;
                    let init_tx_slot = Arc::new(Mutex::new(Some(init_tx)));
                    let init_tx_err = init_tx_slot.clone();
                    let ready_flag = Arc::new(AtomicBool::new(false));
                    let cb_rt_ready = cb_rt.clone();
                    let rate_ready = c_out_rate.clone();
                    let eq_ready = initial_eq.clone();
                    let rfn_cb = render_fn.clone();
                    crate::android_audio::run_aaudio_output_loop(
                        shutdown_rx,
                        move |out_rate, _out_channels| {
                            rate_ready.store(out_rate, Ordering::Relaxed);
                            if let Ok(mut rt) = cb_rt_ready.lock() {
                                rt.eq.set_sample_rate(out_rate, &eq_ready);
                            }
                            ready_flag.store(true, Ordering::Release);
                            let max_ring_samples = max_ring_samples_for_rate(out_rate);
                            if let Some(tx) = init_tx_slot.lock().unwrap().take() {
                                let _ = tx.send(Ok((out_rate, max_ring_samples)));
                            }
                        },
                        move |err_msg| {
                            if let Some(tx) = init_tx_err.lock().unwrap().take() {
                                let _ = tx.send(Err(err_msg));
                            }
                        },
                        move |data: &mut [f32], out_rate: u32, out_channels: usize| {
                            rfn_cb(data, out_rate, out_channels);
                        },
                    );
                }
            })
            .map_err(|e| format!("Failed to spawn audio thread: {e}"))?;

        let (_out_rate, max_ring_samples) = init_rx
            .recv()
            .map_err(|_| "Audio thread exited early".to_string())??;

        Ok(Arc::new(Self {
            http_client,
            runtime,
            out_rate: out_rate_atomic,
            max_ring_samples,
            mixer_pair,
            meta,
            is_crossfading_flag,
            eq_cfg,
            event_tx,
            next_deck_id: AtomicU64::new(1),
            paused,
            volume_bits,
            speed_bits,
            gain_bits,
            fade_bits,
            preserve_pitch,
            balance_bits,
            mono,
            crossfade_bits,
            gapless,
            pos_ms,
            dur_ms,
            spectrum_bits,
            wave_bits,
            shutdown_tx: Mutex::new(Some(shutdown_tx)),
        }))
    }

    fn bump_eq_version(&self, reset_filter_state: bool, new_settings: Option<EqualizerSettings>) {
        if let Ok(mut g) = self.eq_cfg.1.lock() {
            if let Some(s) = new_settings {
                g.settings = s;
            }
            if reset_filter_state {
                g.reset_gen = g.reset_gen.wrapping_add(1);
            }
        }
        self.eq_cfg.0.fetch_add(1, Ordering::Release);
    }

    fn spawn_deck_worker(
        &self,
        deck_id: u64,
        track_id: String,
        source: AudioSource,
        start_sec: f64,
        is_preload: bool,
        auto_play: bool,
        abort: Arc<AbortSignal>,
    ) {
        let http_client = self.http_client.clone();
        let runtime = self.runtime.clone();
        let out_rate = self.out_rate.clone();
        let max_ring_samples = self.max_ring_samples;
        let paused = self.paused.clone();
        let speed_bits = self.speed_bits.clone();
        let preserve_pitch = self.preserve_pitch.clone();
        let pos_ms = self.pos_ms.clone();
        let dur_ms = self.dur_ms.clone();
        let mixer_pair = self.mixer_pair.clone();
        let meta = self.meta.clone();
        let event_tx = self.event_tx.clone();

        let thread_name = if is_preload {
            "frf-audio-preload"
        } else {
            "frf-audio-decode"
        };
        if let Err(e) = std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || {
                run_deck_worker(
                    deck_id,
                    track_id,
                    source,
                    start_sec,
                    is_preload,
                    auto_play,
                    abort,
                    http_client,
                    runtime,
                    out_rate,
                    max_ring_samples,
                    paused,
                    speed_bits,
                    preserve_pitch,
                    pos_ms,
                    dur_ms,
                    mixer_pair,
                    meta,
                    event_tx,
                );
            })
        {
            eprintln!("[audio] failed to spawn deck worker: {e}");
        }
    }

    pub fn spectrum_bars(&self) -> [f32; 32] {
        let mut out = [0.0f32; 32];
        if self.paused.load(Ordering::Relaxed) {
            return out;
        }
        for (i, slot) in self.spectrum_bits.iter().enumerate() {
            out[i] = f32::from_bits(slot.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        }
        out
    }

    pub fn waveform_samples(&self) -> [f32; 32] {
        let mut out = [0.0f32; 32];
        if self.paused.load(Ordering::Relaxed) {
            return out;
        }
        for (i, slot) in self.wave_bits.iter().enumerate() {
            out[i] = f32::from_bits(slot.load(Ordering::Relaxed)).clamp(-1.0, 1.0);
        }
        out
    }

    pub fn load(&self, track_id: String, source: AudioSource, start_sec: f64, auto_play: bool) {
        let abort = AbortSignal::new();
        let deck_id = self.next_deck_id.fetch_add(1, Ordering::Relaxed);
        let norm_gain = f32::from_bits(self.gain_bits.load(Ordering::Relaxed)).clamp(0.25, 2.0);
        let start_us = (start_sec.max(0.0) * 1_000_000.0) as u64;

        let (retired_primary, retired_fo, retired_pre) = {
            let (lock, cv) = &*self.mixer_pair;
            let mut m = lock.lock().unwrap();
            m.abort_all();
            let old_p = std::mem::replace(
                &mut m.primary,
                DeckRing::new(
                    deck_id,
                    track_id.clone(),
                    norm_gain,
                    start_us,
                    abort.clone(),
                    self.max_ring_samples,
                ),
            );
            let old_f = m.fading_out.take();
            let old_pre = m.preloaded.take();
            m.pending_transitions.clear();
            cv.notify_all();
            (old_p, old_f, old_pre)
        };
        drop(retired_primary);
        drop(retired_fo);
        drop(retired_pre);

        self.is_crossfading_flag.store(false, Ordering::Relaxed);
        {
            let mut mg = self.meta.lock().unwrap();
            mg.active_track_id = track_id.clone();
            mg.preloaded_track_id = None;
            mg.stream_info = None;
        }
        self.bump_eq_version(true, None);
        self.paused.store(!auto_play, Ordering::Relaxed);
        self.pos_ms.store(start_us, Ordering::Relaxed);
        self.dur_ms.store(0, Ordering::Relaxed);

        self.spawn_deck_worker(deck_id, track_id, source, start_sec, false, auto_play, abort);
    }

    /// Preload an incoming track onto the secondary deck for true overlapping crossfade
    /// or zero-gap gapless transitions without interrupting the currently playing track.
    /// Idempotent if `track_id` is already actively preloading/preloaded.
    #[allow(dead_code)]
    pub fn preload_next(&self, track_id: String, source: AudioSource, norm_gain_db: Option<f32>) {
        if track_id.is_empty() {
            return;
        }
        let abort = AbortSignal::new();
        let deck_id = self.next_deck_id.fetch_add(1, Ordering::Relaxed);
        let norm_gain = norm_gain_from_db(norm_gain_db);

        let retired_pre = {
            let (lock, cv) = &*self.mixer_pair;
            let mut m = lock.lock().unwrap();
            if let Some(ref existing) = m.preloaded {
                if existing.track_id == track_id && !existing.abort.is_aborted() {
                    return;
                }
                existing.abort.trigger();
            }
            let old_pre = std::mem::replace(
                &mut m.preloaded,
                Some(DeckRing::new(
                    deck_id,
                    track_id.clone(),
                    norm_gain,
                    0,
                    abort.clone(),
                    self.max_ring_samples,
                )),
            );
            cv.notify_all();
            old_pre
        };
        drop(retired_pre);

        {
            let mut mg = self.meta.lock().unwrap();
            mg.preloaded_track_id = Some(track_id.clone());
        }

        self.spawn_deck_worker(deck_id, track_id, source, 0.0, true, false, abort);
    }

    #[allow(dead_code)]
    pub fn preload_next_file(&self, track_id: String, path: String) {
        self.preload_next(track_id, AudioSource::File { path }, None);
    }

    #[allow(dead_code)]
    pub fn preload_next_url(
        &self,
        track_id: String,
        url: String,
        user_agent: String,
        initial_chunk: Option<Vec<u8>>,
        total_len: Option<u64>,
        norm_gain_db: Option<f32>,
    ) {
        self.preload_next(
            track_id,
            AudioSource::Http {
                url,
                user_agent,
                initial_chunk,
                total_len,
            },
            norm_gain_db,
        );
    }

    #[allow(dead_code)]
    pub fn clear_preloaded_next(&self) {
        let retired_pre = {
            let (lock, cv) = &*self.mixer_pair;
            let mut m = lock.lock().unwrap();
            let old = m.preloaded.take();
            if let Some(ref pre) = old {
                pre.abort.trigger();
                cv.notify_all();
            }
            old
        };
        drop(retired_pre);
        self.meta.lock().unwrap().preloaded_track_id = None;
    }

    /// Immediately start an overlapping equal-power crossfade from the active primary deck
    /// into the preloaded secondary deck over `duration_secs`. Returns `true` if Deck B
    /// was pre-buffered and ready, `false` otherwise.
    #[allow(dead_code)]
    pub fn start_crossfade_now(&self, duration_secs: f32) -> bool {
        let cur_rate = self.out_rate.load(Ordering::Relaxed).max(8000);
        let total_frames = ((duration_secs.clamp(0.05, 12.0) as f64) * (cur_rate as f64))
            .round()
            .max(1.0) as u64;
        let mut events = Vec::new();
        let mut retired_primary = None;
        let mut retired_fading = None;
        let (started, new_pos, new_dur, new_gain, promoted_id, promoted_info, is_cf) = {
            let (lock, cv) = &*self.mixer_pair;
            let mut m = lock.lock().unwrap();
            if m.primary.track_id.is_empty() {
                return false;
            }
            let ok = m.promote_preloaded(
                Some(total_frames),
                &mut events,
                &mut retired_primary,
                &mut retired_fading,
            );
            if ok {
                cv.notify_all();
            }
            (
                ok,
                m.primary.pos_us,
                (m.primary.duration_sec * 1000.0) as u64,
                m.primary.norm_gain,
                m.primary.track_id.clone(),
                m.primary.stream_info.clone(),
                m.fading_out.is_some(),
            )
        };
        drop(retired_primary);
        drop(retired_fading);
        if started {
            self.is_crossfading_flag.store(is_cf, Ordering::Relaxed);
            {
                let mut mg = self.meta.lock().unwrap();
                mg.active_track_id = promoted_id;
                mg.preloaded_track_id = None;
                mg.stream_info = promoted_info;
            }
            self.pos_ms.store(new_pos, Ordering::Relaxed);
            if new_dur > 0 {
                self.dur_ms.store(new_dur, Ordering::Relaxed);
            }
            self.gain_bits.store(new_gain.to_bits(), Ordering::Relaxed);
            for ev in events {
                let _ = self.event_tx.send(ev);
            }
        }
        started
    }

    #[allow(dead_code)]
    pub fn take_transition(&self) -> Option<TrackTransition> {
        let (lock, _) = &*self.mixer_pair;
        lock.lock().unwrap().pending_transitions.pop_front()
    }

    #[allow(dead_code)]
    pub fn active_track_id(&self) -> Option<String> {
        let g = self.meta.lock().unwrap();
        if g.active_track_id.is_empty() {
            None
        } else {
            Some(g.active_track_id.clone())
        }
    }

    #[allow(dead_code)]
    pub fn preloaded_track_id(&self) -> Option<String> {
        self.meta.lock().unwrap().preloaded_track_id.clone()
    }

    #[allow(dead_code)]
    pub fn is_crossfading(&self) -> bool {
        self.is_crossfading_flag.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn set_crossfade_secs(&self, secs: f32) {
        self.crossfade_bits
            .store(secs.clamp(0.0, 12.0).to_bits(), Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn crossfade_secs(&self) -> f32 {
        f32::from_bits(self.crossfade_bits.load(Ordering::Relaxed)).clamp(0.0, 12.0)
    }

    #[allow(dead_code)]
    pub fn set_gapless(&self, enabled: bool) {
        self.gapless.store(enabled, Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn is_gapless(&self) -> bool {
        self.gapless.load(Ordering::Relaxed)
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    /// Returns true if the primary deck is missing, already errored/ended, or drained at EOF —
    /// so `play()` reloads the track cleanly instead of resuming into silence or a dead decoder.
    #[allow(dead_code)]
    pub fn primary_needs_reload(&self) -> bool {
        let (lock, _) = &*self.mixer_pair;
        let m = lock.lock().unwrap();
        m.primary.needs_reload()
    }

    pub fn stop(&self) {
        self.paused.store(true, Ordering::Relaxed);
        let (retired_primary, retired_fo, retired_pre) = {
            let (lock, cv) = &*self.mixer_pair;
            let mut m = lock.lock().unwrap();
            m.abort_all();
            let old_p = std::mem::replace(&mut m.primary, DeckRing::empty());
            let old_f = m.fading_out.take();
            let old_pre = m.preloaded.take();
            m.pending_transitions.clear();
            cv.notify_all();
            (old_p, old_f, old_pre)
        };
        drop(retired_primary);
        drop(retired_fo);
        drop(retired_pre);

        self.is_crossfading_flag.store(false, Ordering::Relaxed);
        *self.meta.lock().unwrap() = MixerMeta::default();
        self.bump_eq_version(true, None);
        self.pos_ms.store(0, Ordering::Relaxed);
        self.dur_ms.store(0, Ordering::Relaxed);
    }

    pub fn seek(&self, seconds: f64) {
        let clamped = seconds.max(0.0);
        let target_us = (clamped * 1_000_000.0) as u64;
        let cur_rate = self.out_rate.load(Ordering::Relaxed).max(8000);
        let fade_in_frames = (cur_rate / 160).max(32);
        let retired_fo = {
            let (lock, cv) = &*self.mixer_pair;
            let mut m = lock.lock().unwrap();
            let old_fo = m.fading_out.take();
            if let Some(ref fo) = old_fo {
                fo.deck.abort.trigger();
            }
            if !m.primary.track_id.is_empty() {
                *m.primary.pending_seek.lock().unwrap() = Some(clamped);
                m.primary.samples.clear();
                m.primary.eof = false;
                m.primary.ended_notified = false;
                m.primary.ready = false;
                m.primary.underrun_rebuffering = false;
                m.primary.fade_in_rem = fade_in_frames;
                m.primary.fade_in_total = fade_in_frames;
                m.primary.last_raw_l = 0.0;
                m.primary.last_raw_r = 0.0;
                m.primary.pos_us = target_us;
            }
            cv.notify_all();
            old_fo
        };
        drop(retired_fo);
        self.is_crossfading_flag.store(false, Ordering::Relaxed);
        self.pos_ms.store(target_us, Ordering::Relaxed);
    }

    pub fn set_volume(&self, volume: f32) {
        self.volume_bits
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn set_speed(&self, speed: f32) {
        let cur_rate = self.out_rate.load(Ordering::Relaxed).max(8000);
        let fallback_us = self.pos_ms.load(Ordering::Relaxed);
        apply_speed_change(
            &self.mixer_pair,
            &self.speed_bits,
            &self.is_crossfading_flag,
            cur_rate,
            fallback_us,
            speed,
        );
    }

    #[allow(dead_code)]
    pub fn set_preserve_pitch(&self, enabled: bool) {
        self.preserve_pitch.store(enabled, Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn preserve_pitch(&self) -> bool {
        self.preserve_pitch.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn set_balance(&self, balance: f32) {
        self.balance_bits
            .store(balance.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn balance(&self) -> f32 {
        f32::from_bits(self.balance_bits.load(Ordering::Relaxed)).clamp(-1.0, 1.0)
    }

    #[allow(dead_code)]
    pub fn set_mono(&self, mono: bool) {
        self.mono.store(mono, Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn is_mono(&self) -> bool {
        self.mono.load(Ordering::Relaxed)
    }

    pub fn set_norm_gain_db(&self, gain_db: Option<f32>) {
        let lin = norm_gain_from_db(gain_db);
        self.gain_bits.store(lin.to_bits(), Ordering::Relaxed);
        let (lock, _) = &*self.mixer_pair;
        lock.lock().unwrap().primary.norm_gain = lin;
    }

    pub fn set_fade_multiplier(&self, mult: f32) {
        self.fade_bits
            .store(mult.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn set_eq(&self, settings: EqualizerSettings) {
        self.bump_eq_version(false, Some(settings));
    }

    pub fn output_device_info(&self) -> (String, Vec<String>) {
        #[cfg(target_os = "android")]
        {
            return crate::android_audio::output_device_info();
        }
        #[cfg(not(target_os = "android"))]
        {
            let host = cpal::default_host();
            let default_name = host
                .default_output_device()
                .and_then(|d| d.name().ok())
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "System Default Output".to_string());
            let mut devices = Vec::new();
            if let Ok(iter) = host.output_devices() {
                for dev in iter {
                    if let Ok(name) = dev.name() {
                        if !name.trim().is_empty() && !devices.contains(&name) {
                            devices.push(name);
                        }
                    }
                }
            }
            if devices.is_empty() {
                devices.push(default_name.clone());
            }
            (default_name, devices)
        }
    }

    /// Sets the displayed/saved playback position (without touching an active decoder) —
    /// used on startup to restore `last_session.position` and keep it steady while resolving.
    pub fn set_position_sec(&self, seconds: f64) {
        let clamped = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        let target_us = (clamped * 1_000_000.0).round() as u64;
        self.pos_ms.store(target_us, Ordering::Relaxed);
    }

    pub fn current_time_sec(&self) -> f64 {
        self.pos_ms.load(Ordering::Relaxed) as f64 / 1_000_000.0
    }

    pub fn duration_sec(&self) -> f64 {
        self.dur_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    #[allow(dead_code)]
    pub fn output_sample_rate(&self) -> u32 {
        self.out_rate.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn current_stream_info(&self) -> Option<AudioStreamInfo> {
        self.meta.lock().unwrap().stream_info.clone()
    }
}

#[derive(Default)]
struct ResampleState {
    phase: f64,
    has_prev: bool,
    prev_l: f32,
    prev_r: f32,
}

impl ResampleState {
    fn reset(&mut self) {
        self.phase = 0.0;
        self.has_prev = false;
        self.prev_l = 0.0;
        self.prev_r = 0.0;
    }
}

struct ActiveDecoder {
    #[allow(dead_code)]
    track_id: String,
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track_idx: u32,
    src_rate: u32,
    #[allow(dead_code)]
    src_channels: usize,
    sample_buf: Option<SampleBuffer<f32>>,
    resample: ResampleState,
    #[allow(dead_code)]
    abort: Arc<AbortSignal>,
}

fn open_decoder(
    track_id: String,
    source: AudioSource,
    start_sec: f64,
    out_rate: u32,
    http_client: &reqwest::Client,
    runtime: &tokio::runtime::Handle,
    abort: Arc<AbortSignal>,
) -> Result<(ActiveDecoder, f64, f64, AudioStreamInfo), String> {
    let mut hint = Hint::new();
    let (media_source, known_byte_len): (Box<dyn MediaSource>, Option<u64>) = match source {
        AudioSource::File { ref path } => {
            if let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()) {
                hint.with_extension(ext);
            }
            let file = File::open(path).map_err(|e| format!("File open failed: {e}"))?;
            let len = file.metadata().ok().map(|m| m.len());
            (Box::new(file), len)
        }
        AudioSource::Http {
            ref url,
            ref user_agent,
            ref initial_chunk,
            total_len,
        } => {
            if url.contains("mime=audio/mp4")
                || url.contains("mime=audio%2Fmp4")
                || url.contains("itag=140")
                || url.contains(".m4a")
            {
                hint.with_extension("m4a");
            } else if url.contains(".mp3") {
                hint.with_extension("mp3");
            }
            let r = HttpRangeSource::open(
                http_client.clone(),
                runtime.clone(),
                url.clone(),
                user_agent.clone(),
                initial_chunk.clone(),
                total_len,
                abort.clone(),
            )?;
            let len = r.byte_len().or(total_len);
            (Box::new(r), len)
        }
    };

    let mss = MediaSourceStream::new(media_source, Default::default());
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("Audio probe failed: {e}"))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .ok_or_else(|| "No decodable audio track".to_string())?;

    let track_idx = track.id;
    let src_rate = track.codec_params.sample_rate.unwrap_or(44100);
    let src_channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(2);
    let codec_name = codec_label(track.codec_params.codec).to_string();
    let bits_per_sample = track.codec_params.bits_per_sample.unwrap_or(0);
    let time_base = track.codec_params.time_base;
    let dur_sec = match (track.codec_params.n_frames, time_base) {
        (Some(frames), Some(tb)) => {
            let t = tb.calc_time(frames);
            t.seconds as f64 + t.frac
        }
        _ => 0.0,
    };
    let bitrate_kbps = match (known_byte_len, dur_sec > 1.0) {
        (Some(bl), true) if bl > 1024 => (((bl as f64) * 8.0) / (dur_sec * 1000.0)).round() as u32,
        _ => 0,
    };
    let stream_info = AudioStreamInfo {
        codec: codec_name,
        sample_rate: src_rate,
        out_rate,
        channels: src_channels,
        bitrate_kbps,
        bits_per_sample,
        byte_len: known_byte_len,
    };

    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Unsupported codec: {e}"))?;

    let effective_start = if !start_sec.is_finite() || start_sec <= 0.5 {
        0.0
    } else if dur_sec > 2.0 && start_sec >= dur_sec - 1.5 {
        0.0
    } else {
        start_sec
    };

    let mut actual_start_sec = 0.0;
    if effective_start > 0.5 {
        let target = symphonia::core::units::Time::new(
            effective_start as u64,
            effective_start.fract(),
        );
        let seek_res = format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: target,
                    track_id: Some(track_idx),
                },
            )
            .or_else(|_| {
                format.seek(
                    SeekMode::Coarse,
                    SeekTo::Time {
                        time: target,
                        track_id: Some(track_idx),
                    },
                )
            });
        if let Ok(seeked) = seek_res {
            actual_start_sec = if let Some(tb) = time_base {
                let t = tb.calc_time(seeked.actual_ts);
                let s = t.seconds as f64 + t.frac;
                if s.is_finite() && s >= 0.0 {
                    s
                } else {
                    effective_start
                }
            } else {
                effective_start
            };
        }
    }

    Ok((
        ActiveDecoder {
            track_id,
            format,
            decoder,
            track_idx,
            src_rate,
            src_channels,
            sample_buf: None,
            resample: ResampleState::default(),
            abort,
        },
        dur_sec,
        actual_start_sec,
        stream_info,
    ))
}

fn resample_to_stereo(
    src: &[f32],
    frames: usize,
    ch_count: usize,
    step: f64,
    state: &mut ResampleState,
    out: &mut Vec<f32>,
) {
    if frames == 0 || ch_count == 0 {
        return;
    }
    if (step - 1.0).abs() < 1e-4 && ch_count == 2 {
        out.extend_from_slice(&src[..frames * 2]);
        let last = (frames - 1) * 2;
        state.prev_l = src[last];
        state.prev_r = src[last + 1];
        state.has_prev = true;
        state.phase = 0.0;
        return;
    }

    let mut pos = state.phase.max(0.0);
    let first_l = src[0];
    let first_r = if ch_count > 1 { src[1] } else { first_l };
    if state.has_prev {
        while pos < 1.0 {
            let frac = pos as f32;
            out.push(state.prev_l + (first_l - state.prev_l) * frac);
            out.push(state.prev_r + (first_r - state.prev_r) * frac);
            pos += step;
        }
        pos -= 1.0;
    }

    let mut idx = pos.floor() as usize;
    while idx + 1 < frames {
        let i0 = idx * ch_count;
        let i1 = (idx + 1) * ch_count;
        let l0 = src[i0];
        let r0 = if ch_count > 1 { src[i0 + 1] } else { l0 };
        let l1 = src[i1];
        let r1 = if ch_count > 1 { src[i1 + 1] } else { l1 };
        let frac = (pos - idx as f64) as f32;
        out.push(l0 + (l1 - l0) * frac);
        out.push(r0 + (r1 - r0) * frac);
        pos += step;
        idx = pos.floor() as usize;
    }

    let last_i = (frames - 1) * ch_count;
    state.prev_l = src[last_i];
    state.prev_r = if ch_count > 1 {
        src[last_i + 1]
    } else {
        state.prev_l
    };
    state.has_prev = true;
    state.phase = (pos - (frames - 1) as f64).max(0.0);
}

#[inline]
fn flush_resample_tail(state: &mut ResampleState, out: &mut Vec<f32>) {
    if state.has_prev && state.phase < 0.5 {
        out.push(state.prev_l);
        out.push(state.prev_r);
    }
    state.reset();
}

#[allow(clippy::too_many_arguments)]
fn finish_eof_deck(
    deck_id: u64,
    dec: &mut ActiveDecoder,
    wsola: &mut WsolaStretcher,
    speed_bits: &AtomicU32,
    mixer_pair: &(Mutex<MixerState>, Arc<Condvar>),
    batch_buf: &mut Vec<f32>,
    out_scratch: &mut Vec<f32>,
) -> bool {
    out_scratch.clear();
    flush_resample_tail(&mut dec.resample, batch_buf);
    if wsola.is_active() {
        let speed = f32::from_bits(speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.0) as f64;
        wsola.flush(speed, out_scratch);
        batch_buf.extend_from_slice(out_scratch);
    }
    let (lock, _) = mixer_pair;
    let mut m = lock.lock().unwrap();
    if let Some(deck) = m.find_deck_mut(deck_id) {
        if !batch_buf.is_empty() {
            deck.samples.extend(batch_buf.drain(..));
        }
        deck.eof = true;
        deck.ready = true;
        true
    } else {
        batch_buf.clear();
        false
    }
}

#[allow(clippy::too_many_arguments)]
fn run_deck_worker(
    deck_id: u64,
    track_id: String,
    source: AudioSource,
    start_sec: f64,
    is_preload: bool,
    auto_play: bool,
    abort: Arc<AbortSignal>,
    http_client: reqwest::Client,
    runtime: tokio::runtime::Handle,
    out_rate_atomic: Arc<AtomicU32>,
    max_ring_samples: usize,
    paused: Arc<AtomicBool>,
    speed_bits: Arc<AtomicU32>,
    preserve_pitch: Arc<AtomicBool>,
    pos_ms: Arc<AtomicU64>,
    dur_ms: Arc<AtomicU64>,
    mixer_pair: Arc<(Mutex<MixerState>, Arc<Condvar>)>,
    meta: Arc<Mutex<MixerMeta>>,
    event_tx: tokio::sync::mpsc::UnboundedSender<AudioEvent>,
) {
    if abort.is_aborted() {
        return;
    }

    #[cfg(windows)]
    win_rt::boost_decode_thread(is_preload);

    let init_out_rate = out_rate_atomic.load(Ordering::Relaxed).max(8000);
    let (mut dec, dur_sec, actual_start_sec, stream_info) = match open_decoder(
        track_id.clone(),
        source,
        start_sec,
        init_out_rate,
        &http_client,
        &runtime,
        abort.clone(),
    ) {
        Ok(pair) => pair,
        Err(e) => {
            if !abort.is_aborted() {
                let mut should_emit_error = false;
                let mut cleared_pre = false;
                {
                    let (lock, _) = &*mixer_pair;
                    let mut m = lock.lock().unwrap();
                    if is_preload {
                        if m.preloaded.as_ref().is_some_and(|p| p.deck_id == deck_id) {
                            m.preloaded = None;
                            cleared_pre = true;
                        }
                        eprintln!("[audio] preload failed for {track_id}: {e}");
                    } else if m.primary.deck_id == deck_id {
                        m.primary.ended_notified = true;
                        should_emit_error = true;
                    }
                }
                if cleared_pre {
                    meta.lock().unwrap().preloaded_track_id = None;
                }
                if should_emit_error {
                    let _ = event_tx.send(AudioEvent::Error {
                        track_id,
                        message: e,
                    });
                }
            }
            return;
        }
    };

    if abort.is_aborted() {
        return;
    }

    let _ = (dec.src_channels, &dec.track_id, &dec.abort);

    // Register opened metadata cleanly in MixerMeta + MixerState
    let actual_start_us = (actual_start_sec.max(0.0) * 1_000_000.0).round() as u64;
    let is_primary_deck = {
        let (lock, _) = &*mixer_pair;
        let mut m = lock.lock().unwrap();
        let is_primary = m.primary.deck_id == deck_id;
        let Some(deck) = m.find_deck_mut(deck_id) else {
            return;
        };
        deck.duration_sec = dur_sec;
        deck.pos_us = actual_start_us;
        deck.stream_info = Some(stream_info.clone());
        deck.ended_notified = false;
        if !is_preload && is_primary {
            // Keep paused synced cleanly while we decode the initial ~83ms burst before ready=true.
            if !auto_play {
                deck.ready = true;
            }
            pos_ms.store(actual_start_us, Ordering::Relaxed);
            dur_ms.store((dur_sec * 1000.0) as u64, Ordering::Relaxed);
            paused.store(!auto_play, Ordering::Relaxed);
        }
        is_primary
    };
    if is_primary_deck && !is_preload {
        let mut mg = meta.lock().unwrap();
        if mg.active_track_id == track_id {
            mg.stream_info = Some(stream_info);
        }
    }
    if !is_preload {
        let _ = event_tx.send(AudioEvent::Loaded {
            track_id: track_id.clone(),
            duration: dur_sec,
        });
    }

    let mut wsola_rate = init_out_rate;
    let mut wsola = WsolaStretcher::new(wsola_rate);
    let mut stereo_scratch: Vec<f32> = Vec::with_capacity(4096);
    let mut out_scratch: Vec<f32> = Vec::with_capacity(8192);
    let mut batch_buf: Vec<f32> = Vec::with_capacity(12288);
    let min_prebuffer_samples = ((init_out_rate as usize / 4).max(1024)) * 2;
    let min_initial_samples = ((init_out_rate as usize / 12).max(1024)) * 2; // ~83ms before initial ready
    let mut sent_initial = is_preload || !auto_play;
    let mut eof_reached = false;

    loop {
        if abort.is_aborted() {
            break;
        }

        // Wait while buffer is full or parked at EOF; wake immediately on drain, seek, or abort.
        let seek_req = {
            let (lock, cv) = &*mixer_pair;
            let mut m = lock.lock().unwrap();
            let Some(deck) = m.find_deck_mut(deck_id) else {
                break;
            };
            let req = deck.pending_seek.lock().unwrap().take();
            if req.is_some() {
                req
            } else if eof_reached || deck.samples.len() >= max_ring_samples {
                if !deck.ready && (eof_reached || deck.samples.len() >= min_prebuffer_samples) {
                    deck.ready = true;
                }
                let (next_m, _) = cv
                    .wait_timeout(m, std::time::Duration::from_millis(25))
                    .unwrap();
                m = next_m;
                let Some(deck2) = m.find_deck_mut(deck_id) else {
                    break;
                };
                let req2 = deck2.pending_seek.lock().unwrap().take();
                if req2.is_none() && (eof_reached || deck2.samples.len() >= max_ring_samples) {
                    continue;
                }
                req2
            } else {
                None
            }
        };

        if let Some(seconds) = seek_req {
            let clamped = seconds.max(0.0);
            let t = symphonia::core::units::Time::new(clamped as u64, clamped.fract());
            let ok = dec
                .format
                .seek(
                    SeekMode::Accurate,
                    SeekTo::Time {
                        time: t,
                        track_id: Some(dec.track_idx),
                    },
                )
                .is_ok()
                || dec
                    .format
                    .seek(
                        SeekMode::Coarse,
                        SeekTo::Time {
                            time: t,
                            track_id: Some(dec.track_idx),
                        },
                    )
                    .is_ok();
            if ok {
                dec.decoder.reset();
                dec.resample.reset();
                wsola.reset();
                batch_buf.clear();
                sent_initial = is_preload || !auto_play;
                eof_reached = false;
                let (lock, cv) = &*mixer_pair;
                let mut m = lock.lock().unwrap();
                if let Some(deck) = m.find_deck_mut(deck_id) {
                    deck.samples.clear();
                    deck.eof = false;
                    deck.ended_notified = false;
                    deck.underrun_rebuffering = false;
                    cv.notify_all();
                }
            }
            continue;
        }

        let cur_out_rate = out_rate_atomic.load(Ordering::Relaxed).max(8000);
        if cur_out_rate != wsola_rate {
            wsola_rate = cur_out_rate;
            wsola = WsolaStretcher::new(wsola_rate);
        }

        match dec.format.next_packet() {
            Ok(packet) => {
                if packet.track_id() != dec.track_idx {
                    continue;
                }
                match dec.decoder.decode(&packet) {
                    Ok(decoded) => {
                        let spec = *decoded.spec();
                        let frames = decoded.frames();
                        if frames == 0 {
                            continue;
                        }
                        let ch_count = spec.channels.count().max(1);
                        let sbuf = dec.sample_buf.get_or_insert_with(|| {
                            SampleBuffer::<f32>::new(decoded.capacity() as u64, spec)
                        });
                        if sbuf.capacity() < frames {
                            *sbuf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                        }
                        sbuf.copy_interleaved_ref(decoded);
                        let src = sbuf.samples();

                        let speed = f32::from_bits(speed_bits.load(Ordering::Relaxed))
                            .clamp(0.5, 2.0) as f64;
                        let keep_pitch = preserve_pitch.load(Ordering::Relaxed);
                        let rate_step = (dec.src_rate.max(8000) as f64) / (cur_out_rate as f64);

                        out_scratch.clear();
                        if WsolaStretcher::should_bypass(speed) {
                            if wsola.is_active() {
                                wsola.flush(1.0, &mut out_scratch);
                            }
                            resample_to_stereo(
                                src,
                                frames,
                                ch_count,
                                rate_step,
                                &mut dec.resample,
                                &mut out_scratch,
                            );
                        } else if keep_pitch {
                            if (rate_step - 1.0).abs() < 1e-4 && ch_count == 2 {
                                dec.resample.reset();
                                wsola.process(&src[..frames * 2], speed, &mut out_scratch);
                            } else {
                                stereo_scratch.clear();
                                resample_to_stereo(
                                    src,
                                    frames,
                                    ch_count,
                                    rate_step,
                                    &mut dec.resample,
                                    &mut stereo_scratch,
                                );
                                wsola.process(&stereo_scratch, speed, &mut out_scratch);
                            }
                        } else {
                            if wsola.is_active() {
                                wsola.flush(1.0, &mut out_scratch);
                            }
                            let vinyl_step = rate_step * speed;
                            resample_to_stereo(
                                src,
                                frames,
                                ch_count,
                                vinyl_step,
                                &mut dec.resample,
                                &mut out_scratch,
                            );
                        }

                        if !out_scratch.is_empty() {
                            batch_buf.extend_from_slice(&out_scratch);
                        }

                        let flush_threshold = if !sent_initial {
                            min_initial_samples
                        } else {
                            4096 // ~42ms batching cuts mixer lock acquisitions by 4x
                        };
                        if batch_buf.len() >= flush_threshold {
                            let (lock, _) = &*mixer_pair;
                            let mut m = lock.lock().unwrap();
                            let Some(deck) = m.find_deck_mut(deck_id) else {
                                break;
                            };
                            deck.samples.extend(batch_buf.drain(..));
                            if !is_preload && !deck.ready && deck.samples.len() >= min_initial_samples {
                                deck.ready = true;
                            } else if is_preload && !deck.ready && deck.samples.len() >= min_prebuffer_samples {
                                deck.ready = true;
                            }
                            sent_initial = true;
                        }
                    }
                    Err(SymphoniaError::DecodeError(_)) => continue,
                    Err(_) => continue,
                }
            }
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                if !finish_eof_deck(
                    deck_id,
                    &mut dec,
                    &mut wsola,
                    &speed_bits,
                    &mixer_pair,
                    &mut batch_buf,
                    &mut out_scratch,
                ) {
                    break;
                }
                eof_reached = true;
            }
            Err(SymphoniaError::ResetRequired) => {
                dec.decoder.reset();
                dec.resample.reset();
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("end of stream") || msg.contains("EndOfStream") {
                    if !finish_eof_deck(
                        deck_id,
                        &mut dec,
                        &mut wsola,
                        &speed_bits,
                        &mixer_pair,
                        &mut batch_buf,
                        &mut out_scratch,
                    ) {
                        break;
                    }
                    eof_reached = true;
                } else {
                    if !abort.is_aborted() {
                        let mut emit_primary_err = false;
                        let mut cleared_pre = false;
                        {
                            let (lock, _) = &*mixer_pair;
                            let mut m = lock.lock().unwrap();
                            if m.primary.deck_id == deck_id {
                                m.primary.ended_notified = true;
                                emit_primary_err = true;
                            } else if m.preloaded.as_ref().is_some_and(|p| p.deck_id == deck_id) {
                                m.preloaded = None;
                                cleared_pre = true;
                                eprintln!("[audio] preload decode error for {track_id}: {msg}");
                            }
                        }
                        if cleared_pre {
                            meta.lock().unwrap().preloaded_track_id = None;
                        }
                        if emit_primary_err {
                            let _ = event_tx.send(AudioEvent::Error {
                                track_id: track_id.clone(),
                                message: msg,
                            });
                        }
                    }
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eq_processor_flat_and_boost_stay_bounded() {
        let mut eq = EqProcessor::new(48000);
        let (l, r) = eq.process_stereo(0.5, -0.5);
        assert!((l - 0.5).abs() < 0.01);
        assert!((r + 0.5).abs() < 0.01);

        eq.apply(&EqualizerSettings {
            enabled: true,
            preset: "bass-boost".into(),
            bands: vec![12.0, 8.0, 0.0, 0.0, 4.0],
            bass_boost: 10.0,
            surround: 8.0,
        });
        for _ in 0..256 {
            let (ol, or) = eq.process_stereo(0.9, -0.9);
            assert!(ol.abs() <= 1.0 && or.abs() <= 1.0);
        }
    }

    #[test]
    fn abort_signal_triggers_cleanly() {
        let sig = AbortSignal::new();
        assert!(!sig.is_aborted());
        sig.trigger();
        assert!(sig.is_aborted());
    }

    #[test]
    fn audio_stream_info_formats_compact_and_detailed_labels() {
        let aac = AudioStreamInfo {
            codec: "AAC".into(),
            sample_rate: 44100,
            out_rate: 48000,
            channels: 2,
            bitrate_kbps: 129,
            bits_per_sample: 0,
            byte_len: Some(4_469_635),
        };
        assert_eq!(aac.compact_badge(), "AAC 129k · 44.1 kHz");
        assert_eq!(aac.detail_line(), "AAC · 129 kbps · 44.1 kHz → 48 kHz · Stereo");

        let flac = AudioStreamInfo {
            codec: "FLAC".into(),
            sample_rate: 48000,
            out_rate: 48000,
            channels: 2,
            bitrate_kbps: 0,
            bits_per_sample: 24,
            byte_len: None,
        };
        assert_eq!(flac.compact_badge(), "FLAC 24-bit · 48 kHz");
        assert_eq!(flac.detail_line(), "FLAC · 24-bit · 48 kHz · Stereo");
    }

    #[test]
    fn wsola_bypass_is_bit_exact_near_1x() {
        assert!(WsolaStretcher::should_bypass(1.0));
        assert!(WsolaStretcher::should_bypass(1.004));
        assert!(WsolaStretcher::should_bypass(0.996));
        assert!(!WsolaStretcher::should_bypass(1.01));
        assert!(!WsolaStretcher::should_bypass(0.99));

        let mut wsola = WsolaStretcher::new(48000);
        let mut input = Vec::with_capacity(2048 * 2);
        for i in 0..2048 {
            let t = i as f32 / 48000.0;
            input.push((std::f32::consts::TAU * 440.0 * t).sin() * 0.7);
            input.push((std::f32::consts::TAU * 660.0 * t).cos() * 0.4);
        }

        for speed in [1.0, 1.004, 0.996] {
            let mut out = Vec::new();
            wsola.process(&input, speed, &mut out);
            assert_eq!(out.len(), input.len(), "bypass len mismatch at speed={speed}");
            for (idx, (&a, &b)) in input.iter().zip(out.iter()).enumerate() {
                assert_eq!(
                    a.to_bits(),
                    b.to_bits(),
                    "bit-exact mismatch at sample {idx} speed={speed}"
                );
            }
            assert!(!wsola.is_active());
        }
    }

    #[test]
    fn wsola_time_stretch_duration_continuity_and_pitch_preservation() {
        let sample_rate = 48000u32;
        let freq_hz = 440.0f64;
        let in_frames = sample_rate as usize; // 1.0 second stereo sine
        let mut input = Vec::with_capacity(in_frames * 2);
        for i in 0..in_frames {
            let s = (std::f64::consts::TAU * freq_hz * (i as f64) / (sample_rate as f64)).sin() as f32;
            input.push(s * 0.8); // Left channel
            input.push(s * 0.4); // Right channel (0.5x of Left to test stereo preservation)
        }

        // Max per-sample delta of a pure 440 Hz sine at 48 kHz with amp 0.8 is ~0.046
        let max_expected_step = 0.12f32;

        for speed in [0.5f64, 0.75, 1.5, 2.0] {
            let mut wsola = WsolaStretcher::new(sample_rate);
            let mut out = Vec::new();
            // Feed in realistic 1024-frame decoded chunks
            for chunk in input.chunks(1024 * 2) {
                wsola.process(chunk, speed, &mut out);
            }
            wsola.flush(speed, &mut out);

            let out_frames = out.len() / 2;
            let expected_frames = (in_frames as f64 / speed).round() as usize;
            let len_err_ratio = (out_frames as f64 - expected_frames as f64).abs() / expected_frames as f64;
            assert!(
                len_err_ratio < 0.08,
                "speed={speed}: got {out_frames} frames, expected ~{expected_frames} (err={len_err_ratio:.3})"
            );

            // Inspect interior steady-state region (skipping final 25ms fade-out)
            let start_f = 1024.min(out_frames / 4);
            let end_f = out_frames.saturating_sub(1500).max(start_f + 2048);
            assert!(end_f <= out_frames && end_f - start_f >= 2048);

            // 1. Waveform continuity (no clicks/steps) & stereo L/R balance preserved
            let mut max_diff_l = 0.0f32;
            let mut rms_l = 0.0f64;
            let mut rms_r = 0.0f64;
            for f in (start_f + 1)..end_f {
                let l_prev = out[(f - 1) * 2];
                let l_cur = out[f * 2];
                let r_cur = out[f * 2 + 1];
                max_diff_l = max_diff_l.max((l_cur - l_prev).abs());
                rms_l += (l_cur as f64) * (l_cur as f64);
                rms_r += (r_cur as f64) * (r_cur as f64);
            }
            assert!(
                max_diff_l < max_expected_step,
                "speed={speed}: discontinuity detected max_diff_l={max_diff_l}"
            );
            let ratio_lr = (rms_l / rms_r.max(1e-12)).sqrt();
            assert!(
                (ratio_lr - 2.0).abs() < 0.05,
                "speed={speed}: stereo L/R ratio drifted to {ratio_lr:.3}"
            );

            // 2. Dominant pitch frequency check (positive zero-crossings estimate)
            let mut crossings = 0usize;
            for f in (start_f + 1)..end_f {
                if out[(f - 1) * 2] <= 0.0 && out[f * 2] > 0.0 {
                    crossings += 1;
                }
            }
            let window_secs = (end_f - start_f) as f64 / sample_rate as f64;
            let est_hz = crossings as f64 / window_secs;
            assert!(
                (est_hz - freq_hz).abs() < 15.0,
                "speed={speed}: pitch shifted! est_hz={est_hz:.1}, expected={freq_hz}"
            );
        }
    }

    #[test]
    fn stereo_balance_and_mono_downmix_math() {
        // Center is unity
        assert_eq!(stereo_balance_gains(0.0), (1.0, 1.0));
        // Full left / full right + clamping
        assert_eq!(stereo_balance_gains(-1.0), (1.0, 0.0));
        assert_eq!(stereo_balance_gains(-2.5), (1.0, 0.0));
        assert_eq!(stereo_balance_gains(1.0), (0.0, 1.0));
        assert_eq!(stereo_balance_gains(3.0), (0.0, 1.0));

        // Symmetry, monotonicity, and no boost > 1.0 (no clipping)
        let mut prev_lg = 1.0f32;
        for step in 1..=10 {
            let b = step as f32 / 10.0;
            let (lg_r, rg_r) = stereo_balance_gains(b);
            let (lg_l, rg_l) = stereo_balance_gains(-b);
            assert!((rg_r - 1.0).abs() < 1e-6);
            assert!((lg_l - 1.0).abs() < 1e-6);
            assert!((lg_r - rg_l).abs() < 1e-6);
            assert!(lg_r <= prev_lg && lg_r >= 0.0 && lg_r <= 1.0);
            prev_lg = lg_r;
        }

        // Mono downmix: (L + R) * 0.5 on both channels
        let (ml, mr) = apply_mono_and_balance(0.8, -0.2, true, 0.0);
        assert!((ml - 0.3).abs() < 1e-6);
        assert!((mr - 0.3).abs() < 1e-6);

        // Mono + full-left puts mono downmix strictly on Left and silences Right
        let (ml2, mr2) = apply_mono_and_balance(0.8, 0.4, true, -1.0);
        assert!((ml2 - 0.6).abs() < 1e-6);
        assert_eq!(mr2, 0.0);

        // Stereo + full-right keeps Right only
        let (sl, sr) = apply_mono_and_balance(0.8, 0.4, false, 1.0);
        assert_eq!(sl, 0.0);
        assert!((sr - 0.4).abs() < 1e-6);
    }

    #[test]
    fn dual_deck_crossfade_overlap_mixing() {
        let out_rate = 48000u32;
        let cf_secs = 0.05f32; // 2400 frames
        let cf_frames = 2400usize;
        let pre_frames = 3600usize; // total 6000 frames (0.125s), so cf_secs <= 0.45 * duration

        let abort_a = AbortSignal::new();
        let abort_b = AbortSignal::new();

        let mut deck_a = DeckRing::new(1, "track-a".into(), 1.0, 0, abort_a.clone(), 16384);
        deck_a.ready = true;
        deck_a.ended_notified = false;
        deck_a.eof = true;
        deck_a.duration_sec = (pre_frames + cf_frames) as f64 / out_rate as f64;
        // Deck A carries constant +0.6 on L, +0.2 on R (well below soft-limiter knee 0.8)
        for _ in 0..(pre_frames + cf_frames) {
            deck_a.samples.push_back(0.6);
            deck_a.samples.push_back(0.2);
        }

        let mut deck_b = DeckRing::new(2, "track-b".into(), 1.0, 0, abort_b.clone(), 16384);
        deck_b.ready = true;
        deck_b.ended_notified = false;
        deck_b.eof = false;
        deck_b.duration_sec = 10.0;
        // Deck B carries constant -0.2 on L, +0.5 on R
        for _ in 0..(cf_frames + 1000) {
            deck_b.samples.push_back(-0.2);
            deck_b.samples.push_back(0.5);
        }

        let mut mixer = MixerState::new();
        mixer.primary = deck_a;
        mixer.preloaded = Some(deck_b);

        let mut eq = EqProcessor::new(out_rate);
        let params = RenderParams {
            out_rate,
            out_channels: 2,
            vol: 1.0,
            fade: 1.0,
            speed: 1.0,
            balance: 0.0,
            mono: false,
            crossfade_secs: cf_secs,
            gapless: true,
        };

        let total_render_frames = pre_frames + cf_frames + 400;
        let mut out = vec![0.0f32; total_render_frames * 2];
        let outcome = mixer.render_frames(&mut out, &mut eq, &params);

        // Transition into track-b with was_crossfade = true must have fired
        let tr = mixer
            .pending_transitions
            .pop_front()
            .expect("expected crossfade TrackTransition");
        assert_eq!(tr.from_track_id, "track-a");
        assert_eq!(tr.to_track_id, "track-b");
        assert!(tr.was_crossfade);
        assert!(outcome
            .events
            .iter()
            .any(|e| matches!(e, AudioEvent::Loaded { track_id, .. } if track_id == "track-b")));
        assert!(!outcome
            .events
            .iter()
            .any(|e| matches!(e, AudioEvent::Ended { .. })));

        // Before crossfade begins (frame 500): purely Deck A
        assert!((out[500 * 2] - 0.6).abs() < 0.02);
        assert!((out[500 * 2 + 1] - 0.2).abs() < 0.02);

        // Midpoint of crossfade (frame pre_frames + cf_frames / 2): equal-power mix of A & B!
        let mid = pre_frames + cf_frames / 2;
        let expected_mid_l =
            0.6 * std::f32::consts::FRAC_1_SQRT_2 + (-0.2) * std::f32::consts::FRAC_1_SQRT_2;
        let expected_mid_r =
            0.2 * std::f32::consts::FRAC_1_SQRT_2 + 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (out[mid * 2] - expected_mid_l).abs() < 0.03,
            "mid L got {}, expected {}",
            out[mid * 2],
            expected_mid_l
        );
        assert!(
            (out[mid * 2 + 1] - expected_mid_r).abs() < 0.03,
            "mid R got {}, expected {}",
            out[mid * 2 + 1],
            expected_mid_r
        );

        // After crossfade completes: fading_out cleared, Deck A aborted, purely Deck B
        assert!(mixer.fading_out.is_none());
        assert!(abort_a.is_aborted());
        assert!(!abort_b.is_aborted());
        let after = pre_frames + cf_frames + 200;
        assert!((out[after * 2] - (-0.2)).abs() < 0.02);
        assert!((out[after * 2 + 1] - 0.5).abs() < 0.02);
    }

    #[test]
    fn dual_deck_crossfade_triggers_by_remaining_duration_before_eof() {
        let out_rate = 48000u32;
        let abort_a = AbortSignal::new();
        let abort_b = AbortSignal::new();

        // Simulate a 120s streaming track at 117.99s (2.01s remaining) with 2.0s crossfade and eof=false
        let start_us = 117_990_000u64;
        let mut deck_a = DeckRing::new(1, "stream-a".into(), 1.0, start_us, abort_a.clone(), 8192);
        deck_a.ready = true;
        deck_a.ended_notified = false;
        deck_a.eof = false;
        deck_a.duration_sec = 120.0;
        for _ in 0..4000 {
            deck_a.samples.push_back(0.5);
            deck_a.samples.push_back(0.5);
        }

        let mut deck_b = DeckRing::new(2, "stream-b".into(), 1.0, 0, abort_b.clone(), 8192);
        deck_b.ready = true;
        deck_b.ended_notified = false;
        deck_b.eof = false;
        deck_b.duration_sec = 180.0;
        for _ in 0..4000 {
            deck_b.samples.push_back(-0.3);
            deck_b.samples.push_back(-0.3);
        }

        let mut mixer = MixerState::new();
        mixer.primary = deck_a;
        mixer.preloaded = Some(deck_b);

        let mut eq = EqProcessor::new(out_rate);
        let params = RenderParams {
            out_rate,
            out_channels: 2,
            vol: 1.0,
            fade: 1.0,
            speed: 1.0,
            balance: 0.0,
            mono: false,
            crossfade_secs: 2.0,
            gapless: true,
        };

        // Render 2000 frames (~41.6ms): crosses the 118.00s boundary at ~480 frames!
        let mut out = vec![0.0f32; 2000 * 2];
        let outcome = mixer.render_frames(&mut out, &mut eq, &params);

        let tr = mixer
            .pending_transitions
            .pop_front()
            .expect("expected duration-triggered crossfade transition");
        assert_eq!(tr.from_track_id, "stream-a");
        assert_eq!(tr.to_track_id, "stream-b");
        assert!(tr.was_crossfade);
        assert!(mixer.fading_out.is_some());
        assert_eq!(mixer.primary.track_id, "stream-b");
        assert!(!abort_a.is_aborted()); // Deck A keeps decoding during the 2s fade!
        assert!(outcome.pos_us < 100_000); // Primary pos_us reset cleanly to stream-b start
        assert_eq!(outcome.dur_ms, 180_000);
    }

    #[test]
    fn dual_deck_gapless_zero_silence_transition() {
        let out_rate = 48000u32;
        let abort_a = AbortSignal::new();
        let abort_b = AbortSignal::new();

        let mut deck_a = DeckRing::new(1, "track-a".into(), 1.0, 0, abort_a.clone(), 1024);
        deck_a.ready = true;
        deck_a.ended_notified = false;
        deck_a.eof = true;
        deck_a.duration_sec = 200.0 / out_rate as f64;
        for _ in 0..200 {
            deck_a.samples.push_back(0.5);
            deck_a.samples.push_back(0.5);
        }

        let mut deck_b = DeckRing::new(2, "track-b".into(), 1.0, 0, abort_b.clone(), 1024);
        deck_b.ready = true;
        deck_b.ended_notified = false;
        deck_b.eof = true;
        deck_b.duration_sec = 200.0 / out_rate as f64;
        for _ in 0..200 {
            deck_b.samples.push_back(-0.5);
            deck_b.samples.push_back(-0.5);
        }

        let mut mixer = MixerState::new();
        mixer.primary = deck_a;
        mixer.preloaded = Some(deck_b);

        let mut eq = EqProcessor::new(out_rate);
        let params = RenderParams {
            out_rate,
            out_channels: 2,
            vol: 1.0,
            fade: 1.0,
            speed: 1.0,
            balance: 0.0,
            mono: false,
            crossfade_secs: 0.0,
            gapless: true,
        };

        // Render all 400 frames (200 of A + 200 of B) in one contiguous callback
        let mut out = vec![0.0f32; 400 * 2];
        let outcome = mixer.render_frames(&mut out, &mut eq, &params);

        // Zero silence frames anywhere in 0..400!
        for f in 0..400 {
            assert!(
                out[f * 2].abs() > 0.4,
                "unexpected silence gap at frame {f}: {}",
                out[f * 2]
            );
        }
        assert!((out[199 * 2] - 0.5).abs() < 0.02);
        assert!((out[200 * 2] - (-0.5)).abs() < 0.02);

        // Transition emitted cleanly, and Deck B's final EOF emits Ended
        let tr = mixer
            .pending_transitions
            .pop_front()
            .expect("expected gapless TrackTransition");
        assert_eq!(tr.from_track_id, "track-a");
        assert_eq!(tr.to_track_id, "track-b");
        assert!(!tr.was_crossfade);
        assert!(abort_a.is_aborted());
        assert!(outcome
            .events
            .iter()
            .any(|e| matches!(e, AudioEvent::Loaded { track_id, .. } if track_id == "track-b")));
        assert!(outcome
            .events
            .iter()
            .any(|e| matches!(e, AudioEvent::Ended { track_id } if track_id == "track-b")));
    }

    #[test]
    fn biquad_flushes_subnormals_and_recovers_from_silence() {
        let mut eq = EqProcessor::new(48000);
        eq.apply(&EqualizerSettings {
            enabled: true,
            preset: "bass-boost".into(),
            bands: vec![6.0, 2.0, 0.0, 2.0, 4.0],
            bass_boost: 5.0,
            surround: 3.0,
        });
        for _ in 0..256 {
            let _ = eq.process_stereo(0.5, -0.5);
        }
        // Feed zero input long enough for feedback state to hit zero without subnormals.
        for _ in 0..8192 {
            let _ = eq.process_stereo(0.0, 0.0);
        }
        for b in &eq.bands {
            assert!(b.y1_l == 0.0 || b.y1_l.abs() >= 1e-18);
            assert!(b.y1_r == 0.0 || b.y1_r.abs() >= 1e-18);
        }
        let (ol, or) = eq.process_stereo(0.4, -0.4);
        assert!(ol.is_finite() && or.is_finite());
    }

    #[test]
    fn underrun_rebuffering_smooth_decay_and_fade_in_avoids_buzz() {
        let out_rate = 48000u32;
        let abort = AbortSignal::new();
        let mut deck = DeckRing::new(1, "lag-track".into(), 1.0, 0, abort, 16384);
        deck.ready = true;
        deck.eof = false;
        deck.duration_sec = 60.0;
        // Initial 300 frames (~6ms) at constant +0.6 before mid-stream underrun
        for _ in 0..300 {
            deck.samples.push_back(0.6);
            deck.samples.push_back(0.6);
        }

        let mut mixer = MixerState::new();
        mixer.primary = deck;
        let mut eq = EqProcessor::new(out_rate);
        let params = RenderParams {
            out_rate,
            out_channels: 2,
            vol: 1.0,
            fade: 1.0,
            speed: 1.0,
            balance: 0.0,
            mono: false,
            crossfade_secs: 0.0,
            gapless: true,
        };

        // 1. Drain past available 300 frames -> enters underrun_rebuffering & decays smoothly!
        let mut out1 = vec![0.0f32; 500 * 2];
        let _ = mixer.render_frames(&mut out1, &mut eq, &params);
        assert!(mixer.primary.underrun_rebuffering);
        // Frame 299 -> 300 decays smoothly (~0.54) instead of hard-jumping from 0.6 straight to 0.0!
        assert!(
            out1[300 * 2] > 0.45 && out1[300 * 2] < 0.6,
            "expected smooth decay on underrun onset, got {}",
            out1[300 * 2]
        );
        // Tail settles cleanly down to near-zero.
        assert!(out1[499 * 2].abs() < 0.005);

        // 2. Dribbled small packet (1024 frames < 8000 rebuffer threshold) must NOT sputter!
        for _ in 0..1024 {
            mixer.primary.samples.push_back(0.6);
            mixer.primary.samples.push_back(0.6);
        }
        let mut out2 = vec![0.0f32; 480 * 2];
        let outcome2 = mixer.render_frames(&mut out2, &mut eq, &params);
        assert!(mixer.primary.underrun_rebuffering);
        assert_eq!(outcome2.drained_frames, 0);
        assert!(out2.iter().all(|&s| s.abs() < 0.005));

        // 3. Push enough remaining frames to clear the ~167ms hysteresis threshold -> resumes cleanly
        for _ in 0..8000 {
            mixer.primary.samples.push_back(0.6);
            mixer.primary.samples.push_back(0.6);
        }
        let mut out3 = vec![0.0f32; 480 * 2];
        let outcome3 = mixer.render_frames(&mut out3, &mut eq, &params);
        assert!(!mixer.primary.underrun_rebuffering);
        assert_eq!(outcome3.drained_frames, 480);
        // Starts from soft fade-in (small at frame 0, full level by end of 6ms ramp)
        assert!(out3[0].abs() < 0.05);
        assert!(out3[479 * 2] > 0.55);
    }

    #[test]
    fn resample_to_stereo_bridges_packet_boundaries_smoothly() {
        let src_rate = 44100.0f64;
        let out_rate = 48000.0f64;
        let step = src_rate / out_rate;
        let freq = 440.0f64;
        let total_frames = 4410usize;

        let mut pcm = Vec::with_capacity(total_frames * 2);
        for i in 0..total_frames {
            let s = (std::f64::consts::TAU * freq * (i as f64) / src_rate).sin() as f32;
            pcm.push(s);
            pcm.push(s);
        }

        // Resample in small 256-frame packets across 17 packet boundaries
        let mut state = ResampleState::default();
        let mut out = Vec::new();
        for chunk in pcm.chunks(256 * 2) {
            let frames = chunk.len() / 2;
            resample_to_stereo(chunk, frames, 2, step, &mut state, &mut out);
        }
        flush_resample_tail(&mut state, &mut out);

        let out_frames = out.len() / 2;
        assert!(out_frames > 4700 && out_frames < 4850);
        // Max expected delta of a 440 Hz sine @ 48 kHz is ~0.0576; verify no packet-edge spikes!
        let mut max_diff = 0.0f32;
        for f in 1..out_frames.saturating_sub(2) {
            max_diff = max_diff.max((out[f * 2] - out[(f - 1) * 2]).abs());
        }
        assert!(
            max_diff < 0.075,
            "unexpected discontinuity across packet boundary: max_diff={max_diff}"
        );
    }

    #[test]
    fn dft_twiddle_table_matches_direct_trig() {
        let tw = dft_twiddle_table();
        assert_eq!(tw.len(), 32 * 64);
        for k in [0usize, 7, 31] {
            let freq = 1.0 + (k as f32) * 0.9;
            for j in [0usize, 19, 63] {
                let ang = std::f32::consts::TAU * freq * (j as f32) / 64.0;
                let (sa, ca) = ang.sin_cos();
                let (tc, ts) = tw[k * 64 + j];
                assert!((tc - ca).abs() < 1e-6);
                assert!((ts - (-sa)).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn chunk_http_error_context_and_retry_policy() {
        assert_eq!(
            extract_url_host("https://rr3---sn-demo.googlevideo.com/videoplayback?itag=140"),
            "rr3---sn-demo.googlevideo.com"
        );
        let msg = format_chunk_http_error(
            401,
            1,
            65_536,
            131_071,
            "https://rr3---sn-demo.googlevideo.com/videoplayback?itag=140",
        );
        assert!(msg.contains("HTTP 401"));
        assert!(msg.contains("chunk 1"));
        assert!(msg.contains("bytes=65536-131071"));
        assert!(msg.contains("rr3---sn-demo.googlevideo.com"));
        assert!(is_fatal_chunk_auth_err(&msg));
        assert!(is_fatal_chunk_auth_err("HTTP 403 (chunk 0)"));
        assert!(!is_fatal_chunk_auth_err("HTTP 503 (chunk 0)"));

        // 403 fails immediately; 401 retries once with Connection: close then stops.
        assert_eq!(chunk_http_retry_policy(403, 0), (true, false));
        assert_eq!(chunk_http_retry_policy(401, 0), (false, true));
        assert_eq!(chunk_http_retry_policy(401, 1), (true, true));
        assert_eq!(chunk_http_retry_policy(503, 0), (false, true));
    }

    #[test]
    fn deck_primary_reload_flags_empty_errored_and_drained_eof() {
        let mut deck = DeckRing::empty();
        assert!(deck.needs_reload());
        deck.track_id = "t1".into();
        deck.ended_notified = false;
        deck.samples.push_back(0.1);
        assert!(!deck.needs_reload());
        deck.ended_notified = true;
        assert!(deck.needs_reload());
        deck.ended_notified = false;
        deck.eof = true;
        deck.samples.clear();
        assert!(deck.needs_reload());
    }

    #[test]
    fn speed_change_flushes_stale_buffer_and_queues_seek() {
        let mut primary = DeckRing::empty();
        primary.track_id = "yt-test".into();
        primary.duration_sec = 180.0;
        primary.pos_us = 42_500_000;
        primary.ready = true;
        primary.samples.extend(vec![0.1f32; 4096]);
        let pending_seek = primary.pending_seek.clone();
        let mixer_pair = (
            Mutex::new(MixerState {
                primary,
                fading_out: None,
                preloaded: None,
                pending_transitions: VecDeque::new(),
            }),
            Arc::new(Condvar::new()),
        );
        let speed_bits = AtomicU32::new(1.0f32.to_bits());
        let is_cf = AtomicBool::new(true);

        // No-op when unchanged
        apply_speed_change(&mixer_pair, &speed_bits, &is_cf, 48_000, 42_500_000, 1.0);
        assert!(pending_seek.lock().unwrap().is_none());
        assert_eq!(mixer_pair.0.lock().unwrap().primary.samples.len(), 4096);
        assert!(is_cf.load(Ordering::Relaxed));

        // Meaningful change flushes stale samples and queues an immediate seek to current position
        apply_speed_change(&mixer_pair, &speed_bits, &is_cf, 48_000, 42_500_000, 1.5);
        let seek_at = pending_seek.lock().unwrap().take().expect("queued seek");
        assert!((seek_at - 42.5).abs() < 0.05);
        assert!(mixer_pair.0.lock().unwrap().primary.samples.is_empty());
        assert!(!mixer_pair.0.lock().unwrap().primary.ready);
        assert!(!is_cf.load(Ordering::Relaxed));
        assert!((f32::from_bits(speed_bits.load(Ordering::Relaxed)) - 1.5).abs() < 0.001);
    }
}

/// Stores the new speed and, if it changed meaningfully while audio is buffered,
/// flushes stale old-speed PCM from the 5s ring buffer and queues an immediate seek
/// from cached chunks so the change is heard in ~80-120ms instead of after 5 seconds.
fn apply_speed_change(
    mixer_pair: &(Mutex<MixerState>, Arc<Condvar>),
    speed_bits: &AtomicU32,
    is_crossfading_flag: &AtomicBool,
    out_rate: u32,
    fallback_us: u64,
    speed: f32,
) {
    let clamped = speed.clamp(0.5, 2.0);
    let old = f32::from_bits(speed_bits.swap(clamped.to_bits(), Ordering::Relaxed));
    if (clamped - old).abs() < 0.01 {
        return;
    }
    let fade_in_frames = (out_rate.max(8000) / 160).max(32);
    let retired_fo = {
        let (lock, cv) = mixer_pair;
        let mut m = lock.lock().unwrap();
        let should_flush = !m.primary.track_id.is_empty()
            && !m.primary.samples.is_empty()
            && m.primary.duration_sec > 0.0;
        if !should_flush {
            return;
        }
        let cur_us = if m.primary.pos_us > 0 {
            m.primary.pos_us
        } else {
            fallback_us
        };
        let max_seek = (m.primary.duration_sec - 0.1).max(0.0);
        let target_sec = (cur_us as f64 / 1_000_000.0).clamp(0.0, max_seek);
        let old_fo = m.fading_out.take();
        if let Some(ref fo) = old_fo {
            fo.deck.abort.trigger();
        }
        *m.primary.pending_seek.lock().unwrap() = Some(target_sec);
        m.primary.samples.clear();
        m.primary.eof = false;
        m.primary.ended_notified = false;
        m.primary.ready = false;
        m.primary.underrun_rebuffering = false;
        m.primary.fade_in_rem = fade_in_frames;
        m.primary.fade_in_total = fade_in_frames;
        m.primary.last_raw_l = 0.0;
        m.primary.last_raw_r = 0.0;
        cv.notify_all();
        old_fo
    };
    drop(retired_fo);
    is_crossfading_flag.store(false, Ordering::Relaxed);
}
