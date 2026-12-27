//! Pure-Rust Android AAudio output backend (`libaaudio.so`, API 26+).
//!
//! Zero C++ dependencies, zero `oboe-sys` / `libc++_shared` bloat. Feeds directly from the shared
//! `AudioEngine` DSP mixer (`MixerState::render_frames`: EQ, bass boost, surround, WSOLA pitch-
//! preserving speed, overlapping dual-deck crossfade, zero-gap gapless, balance, mono, spectrum,
//! waveform).

use std::sync::Mutex;

/// AAudio C ABI constants verified against Android NDK 30 `aaudio/AAudio.h` (API 26+).
pub const AAUDIO_OK: i32 = 0;
pub const AAUDIO_UNSPECIFIED: i32 = 0;
pub const AAUDIO_DIRECTION_OUTPUT: i32 = 0;
pub const AAUDIO_FORMAT_PCM_I16: i32 = 1;
pub const AAUDIO_FORMAT_PCM_FLOAT: i32 = 2;
pub const AAUDIO_SHARING_MODE_SHARED: i32 = 1;
pub const AAUDIO_PERFORMANCE_MODE_NONE: i32 = 10;
pub const AAUDIO_USAGE_MEDIA: i32 = 1;
pub const AAUDIO_CONTENT_TYPE_MUSIC: i32 = 2;
pub const AAUDIO_CALLBACK_RESULT_CONTINUE: i32 = 0;
pub const AAUDIO_CALLBACK_RESULT_STOP: i32 = 1;
pub const AAUDIO_ERROR_DISCONNECTED: i32 = -899;

#[derive(Clone, Debug)]
struct ReportedOutputState {
    device_name: String,
    device_kind: String,
    known_devices: Vec<String>,
    backend_label: String,
    sample_rate: u32,
}

impl Default for ReportedOutputState {
    fn default() -> Self {
        Self {
            device_name: "Android Audio Output".to_string(),
            device_kind: "speaker".to_string(),
            known_devices: vec!["Android Audio Output".to_string()],
            backend_label: "Android AAudio (PCM Float)".to_string(),
            sample_rate: 48_000,
        }
    }
}

static OUTPUT_STATE: Mutex<Option<ReportedOutputState>> = Mutex::new(None);

fn with_output_state<R>(f: impl FnOnce(&mut ReportedOutputState) -> R) -> R {
    let mut g = OUTPUT_STATE.lock().unwrap();
    let st = g.get_or_insert_with(ReportedOutputState::default);
    f(st)
}

/// Called when Android Java reports an output audio route change (Speaker / Bluetooth / USB / Wired).
pub fn set_reported_output_device(name: &str, kind: &str) {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return;
    }
    let clean_kind = if kind.trim().is_empty() {
        "speaker"
    } else {
        kind.trim()
    };
    with_output_state(|st| {
        st.device_name = clean_name.to_string();
        st.device_kind = clean_kind.to_string();
        if !st.known_devices.iter().any(|d| d == clean_name) {
            st.known_devices.push(clean_name.to_string());
        }
    });
}

pub fn set_active_stream_format(sample_rate: u32, format: i32) {
    with_output_state(|st| {
        st.sample_rate = sample_rate;
        st.backend_label = match format {
            AAUDIO_FORMAT_PCM_FLOAT => "Android AAudio (PCM Float)".to_string(),
            AAUDIO_FORMAT_PCM_I16 => "Android AAudio (PCM I16)".to_string(),
            _ => "Android AAudio".to_string(),
        };
    });
}

pub fn output_device_info() -> (String, Vec<String>) {
    with_output_state(|st| (st.device_name.clone(), st.known_devices.clone()))
}

pub fn active_backend_label() -> String {
    with_output_state(|st| st.backend_label.clone())
}

pub fn active_device_kind() -> String {
    with_output_state(|st| st.device_kind.clone())
}

pub fn active_sample_rate() -> u32 {
    with_output_state(|st| st.sample_rate)
}

/// Convert normalized `f32` PCM sample in `[-1.0, 1.0]` into saturated `i16` PCM (for fallback
/// devices that only expose `AAUDIO_FORMAT_PCM_I16`).
#[inline]
pub fn f32_to_i16_sample(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    let clamped = sample.clamp(-1.0, 1.0);
    if clamped >= 1.0 {
        i16::MAX
    } else if clamped <= -1.0 {
        i16::MIN
    } else {
        (clamped * 32767.0).round() as i16
    }
}

/// Convert an `f32` slice into an `i16` output slice without heap allocation.
pub fn convert_f32_to_i16_slice(src: &[f32], dst: &mut [i16]) {
    let n = src.len().min(dst.len());
    for i in 0..n {
        dst[i] = f32_to_i16_sample(src[i]);
    }
}

#[cfg(target_os = "android")]
mod ffi {
    use super::*;
    use std::ffi::c_void;
    use std::sync::{mpsc, Arc};

    #[repr(C)]
    pub struct AAudioStreamBuilder {
        _private: [u8; 0],
    }

    #[repr(C)]
    pub struct AAudioStream {
        _private: [u8; 0],
    }

    pub type AAudioDataCallback = extern "C" fn(
        stream: *mut AAudioStream,
        user_data: *mut c_void,
        audio_data: *mut c_void,
        num_frames: i32,
    ) -> i32;

    pub type AAudioErrorCallback =
        extern "C" fn(stream: *mut AAudioStream, user_data: *mut c_void, error: i32);

    // Strictly API 26+ AAudio symbols only (guaranteed present on Android 8.0–16).
    #[link(name = "aaudio")]
    extern "C" {
        fn AAudio_createStreamBuilder(builder: *mut *mut AAudioStreamBuilder) -> i32;
        fn AAudioStreamBuilder_setDirection(builder: *mut AAudioStreamBuilder, direction: i32);
        fn AAudioStreamBuilder_setFormat(builder: *mut AAudioStreamBuilder, format: i32);
        fn AAudioStreamBuilder_setChannelCount(builder: *mut AAudioStreamBuilder, count: i32);
        fn AAudioStreamBuilder_setSampleRate(builder: *mut AAudioStreamBuilder, rate: i32);
        fn AAudioStreamBuilder_setSharingMode(builder: *mut AAudioStreamBuilder, mode: i32);
        fn AAudioStreamBuilder_setPerformanceMode(builder: *mut AAudioStreamBuilder, mode: i32);
        fn AAudioStreamBuilder_setDataCallback(
            builder: *mut AAudioStreamBuilder,
            callback: AAudioDataCallback,
            user_data: *mut c_void,
        );
        fn AAudioStreamBuilder_setErrorCallback(
            builder: *mut AAudioStreamBuilder,
            callback: AAudioErrorCallback,
            user_data: *mut c_void,
        );
        fn AAudioStreamBuilder_openStream(
            builder: *mut AAudioStreamBuilder,
            stream: *mut *mut AAudioStream,
        ) -> i32;
        fn AAudioStreamBuilder_delete(builder: *mut AAudioStreamBuilder) -> i32;

        fn AAudioStream_requestStart(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_requestStop(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_close(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_getSampleRate(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_getChannelCount(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_getFormat(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_getFramesPerBurst(stream: *mut AAudioStream) -> i32;
        fn AAudioStream_setBufferSizeInFrames(
            stream: *mut AAudioStream,
            num_frames: i32,
        ) -> i32;
    }

    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: libc::c_int, tag: *const libc::c_char, text: *const libc::c_char) -> libc::c_int;
    }

    fn log_audio(prio: libc::c_int, msg: &str) {
        if let (Ok(tag), Ok(text)) = (std::ffi::CString::new("FRFAudio"), std::ffi::CString::new(msg)) {
            unsafe {
                __android_log_write(prio, tag.as_ptr(), text.as_ptr());
            }
        }
    }

    /// Calls API 28+ `AAudioStreamBuilder_setUsage` and `AAudioStreamBuilder_setContentType` via
    /// `dlsym` so Android 8.0/8.1 (API 26–27) stays binary-compatible while Android 9–16 classify
    /// our stream strictly as `USAGE_MEDIA` / `CONTENT_TYPE_MUSIC`.
    unsafe fn apply_media_attributes_if_available(builder: *mut AAudioStreamBuilder) {
        type SetAttrFn = unsafe extern "C" fn(*mut AAudioStreamBuilder, i32);
        let usage_sym = libc::dlsym(
            libc::RTLD_DEFAULT,
            b"AAudioStreamBuilder_setUsage\0".as_ptr() as *const libc::c_char,
        );
        if !usage_sym.is_null() {
            let set_usage: SetAttrFn = std::mem::transmute(usage_sym);
            set_usage(builder, AAUDIO_USAGE_MEDIA);
        }
        let content_sym = libc::dlsym(
            libc::RTLD_DEFAULT,
            b"AAudioStreamBuilder_setContentType\0".as_ptr() as *const libc::c_char,
        );
        if !content_sym.is_null() {
            let set_content: SetAttrFn = std::mem::transmute(content_sym);
            set_content(builder, AAUDIO_CONTENT_TYPE_MUSIC);
        }
    }

    type RenderFn = dyn Fn(&mut [f32], u32, usize) + Send + Sync + 'static;

    struct CallbackContext {
        render: Arc<RenderFn>,
        sample_rate: u32,
        channels: usize,
        format: i32,
        scratch_f32: Vec<f32>,
        reconnect_tx: mpsc::Sender<i32>,
    }

    extern "C" fn data_callback(
        _stream: *mut AAudioStream,
        user_data: *mut c_void,
        audio_data: *mut c_void,
        num_frames: i32,
    ) -> i32 {
        if user_data.is_null() || audio_data.is_null() || num_frames <= 0 {
            return AAUDIO_CALLBACK_RESULT_CONTINUE;
        }
        // AAudio guarantees data_callback is never invoked concurrently across threads.
        let ctx = unsafe { &mut *(user_data as *mut CallbackContext) };
        let sample_count = (num_frames as usize).saturating_mul(ctx.channels.max(1));
        if sample_count == 0 {
            return AAUDIO_CALLBACK_RESULT_CONTINUE;
        }

        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if ctx.format == AAUDIO_FORMAT_PCM_FLOAT {
                let slice =
                    unsafe { std::slice::from_raw_parts_mut(audio_data as *mut f32, sample_count) };
                (ctx.render)(slice, ctx.sample_rate, ctx.channels);
            } else if ctx.format == AAUDIO_FORMAT_PCM_I16 {
                if ctx.scratch_f32.len() < sample_count {
                    ctx.scratch_f32.resize(sample_count, 0.0);
                }
                let f32_buf = &mut ctx.scratch_f32[..sample_count];
                (ctx.render)(f32_buf, ctx.sample_rate, ctx.channels);
                let out_i16 =
                    unsafe { std::slice::from_raw_parts_mut(audio_data as *mut i16, sample_count) };
                convert_f32_to_i16_slice(f32_buf, out_i16);
            }
        }));

        if res.is_err() {
            return AAUDIO_CALLBACK_RESULT_STOP;
        }
        AAUDIO_CALLBACK_RESULT_CONTINUE
    }

    extern "C" fn error_callback(
        _stream: *mut AAudioStream,
        user_data: *mut c_void,
        error: i32,
    ) {
        if user_data.is_null() {
            return;
        }
        // Per AAudio docs, NEVER close or reopen stream inside error_callback; signal manager thread.
        let ctx = unsafe { &*(user_data as *const CallbackContext) };
        let _ = ctx.reconnect_tx.send(error);
    }

    struct OpenStreamHandle {
        stream: *mut AAudioStream,
        ctx_ptr: *mut CallbackContext,
        sample_rate: u32,
        channels: usize,
        format: i32,
    }

    impl OpenStreamHandle {
        fn close(self) {
            unsafe {
                let _ = AAudioStream_requestStop(self.stream);
                let _ = AAudioStream_close(self.stream);
                // Safe to drop CallbackContext AFTER AAudioStream_close guarantees callbacks ceased.
                drop(Box::from_raw(self.ctx_ptr));
            }
        }
    }

    fn open_stream_with_format(
        preferred_rate: Option<u32>,
        format: i32,
        render: Arc<RenderFn>,
        reconnect_tx: mpsc::Sender<i32>,
    ) -> Result<OpenStreamHandle, String> {
        let mut builder: *mut AAudioStreamBuilder = std::ptr::null_mut();
        let rc = unsafe { AAudio_createStreamBuilder(&mut builder) };
        if rc != AAUDIO_OK || builder.is_null() {
            return Err(format!("AAudio_createStreamBuilder failed: {rc}"));
        }

        let ctx = Box::new(CallbackContext {
            render,
            sample_rate: preferred_rate.unwrap_or(48_000),
            channels: 2,
            format,
            scratch_f32: if format == AAUDIO_FORMAT_PCM_I16 {
                vec![0.0f32; 4096]
            } else {
                Vec::new()
            },
            reconnect_tx,
        });
        let ctx_ptr = Box::into_raw(ctx);

        unsafe {
            AAudioStreamBuilder_setDirection(builder, AAUDIO_DIRECTION_OUTPUT);
            AAudioStreamBuilder_setFormat(builder, format);
            AAudioStreamBuilder_setChannelCount(builder, 2);
            if let Some(rate) = preferred_rate {
                AAudioStreamBuilder_setSampleRate(builder, rate as i32);
            } else {
                AAudioStreamBuilder_setSampleRate(builder, AAUDIO_UNSPECIFIED);
            }
            AAudioStreamBuilder_setSharingMode(builder, AAUDIO_SHARING_MODE_SHARED);
            // Music playback prefers glitch-free buffering & battery efficiency over ultra-low latency.
            AAudioStreamBuilder_setPerformanceMode(builder, AAUDIO_PERFORMANCE_MODE_NONE);
            apply_media_attributes_if_available(builder);
            AAudioStreamBuilder_setDataCallback(builder, data_callback, ctx_ptr as *mut c_void);
            AAudioStreamBuilder_setErrorCallback(builder, error_callback, ctx_ptr as *mut c_void);
        }

        let mut stream: *mut AAudioStream = std::ptr::null_mut();
        let open_rc = unsafe { AAudioStreamBuilder_openStream(builder, &mut stream) };
        unsafe {
            let _ = AAudioStreamBuilder_delete(builder);
        }
        if open_rc != AAUDIO_OK || stream.is_null() {
            unsafe {
                drop(Box::from_raw(ctx_ptr));
            }
            return Err(format!("AAudioStreamBuilder_openStream failed: {open_rc}"));
        }

        let actual_rate = unsafe { AAudioStream_getSampleRate(stream) }.max(8_000) as u32;
        let actual_channels = unsafe { AAudioStream_getChannelCount(stream) }.max(1) as usize;
        let actual_format = unsafe { AAudioStream_getFormat(stream) };
        let frames_per_burst = unsafe { AAudioStream_getFramesPerBurst(stream) };
        if frames_per_burst > 0 {
            // Comfortably buffer 4 bursts for rock-solid crackle-free playback during UI/GC/screen-off.
            unsafe {
                let _ = AAudioStream_setBufferSizeInFrames(stream, frames_per_burst.saturating_mul(4));
            }
        }

        // Update context BEFORE starting callbacks so data_callback observes final negotiated values.
        unsafe {
            (*ctx_ptr).sample_rate = actual_rate;
            (*ctx_ptr).channels = actual_channels;
            (*ctx_ptr).format = actual_format;
            if actual_format == AAUDIO_FORMAT_PCM_I16 && (*ctx_ptr).scratch_f32.is_empty() {
                (*ctx_ptr).scratch_f32 = vec![0.0f32; 4096];
            }
        }

        let start_rc = unsafe { AAudioStream_requestStart(stream) };
        if start_rc != AAUDIO_OK {
            unsafe {
                let _ = AAudioStream_close(stream);
                drop(Box::from_raw(ctx_ptr));
            }
            return Err(format!("AAudioStream_requestStart failed: {start_rc}"));
        }

        Ok(OpenStreamHandle {
            stream,
            ctx_ptr,
            sample_rate: actual_rate,
            channels: actual_channels,
            format: actual_format,
        })
    }

    fn open_best_stream(
        preferred_rate: Option<u32>,
        render: Arc<RenderFn>,
        reconnect_tx: mpsc::Sender<i32>,
    ) -> Result<OpenStreamHandle, String> {
        open_stream_with_format(
            preferred_rate,
            AAUDIO_FORMAT_PCM_FLOAT,
            render.clone(),
            reconnect_tx.clone(),
        )
        .or_else(|e1| {
            log_audio(5, &format!("PCM_FLOAT open failed ({e1}), trying PCM_I16"));
            open_stream_with_format(
                preferred_rate,
                AAUDIO_FORMAT_PCM_I16,
                render.clone(),
                reconnect_tx.clone(),
            )
        })
        .or_else(|e2| {
            log_audio(5, &format!("PCM_I16 open failed ({e2}), trying UNSPECIFIED"));
            open_stream_with_format(preferred_rate, AAUDIO_UNSPECIFIED, render, reconnect_tx)
        })
    }

    pub fn run_aaudio_output_loop<OnReady, OnErr, Render>(
        shutdown_rx: mpsc::Receiver<()>,
        on_ready: OnReady,
        on_err: OnErr,
        render: Render,
    ) where
        OnReady: Fn(u32, usize),
        OnErr: Fn(String),
        Render: Fn(&mut [f32], u32, usize) + Send + Sync + 'static,
    {
        let render: Arc<RenderFn> = Arc::new(render);
        let (reconnect_tx, reconnect_rx) = mpsc::channel::<i32>();

        let mut active = match open_best_stream(None, render.clone(), reconnect_tx.clone()) {
            Ok(h) => {
                log_audio(
                    4,
                    &format!(
                        "AAudio stream opened: rate={} ch={} fmt={}",
                        h.sample_rate, h.channels, h.format
                    ),
                );
                h
            }
            Err(e) => {
                log_audio(6, &format!("AAudio initial open failed: {e}"));
                on_err(e);
                return;
            }
        };

        let locked_rate = active.sample_rate;
        set_active_stream_format(active.sample_rate, active.format);
        on_ready(active.sample_rate, active.channels);

        loop {
            match shutdown_rx.try_recv() {
                Ok(()) | Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {}
            }

            match reconnect_rx.recv_timeout(std::time::Duration::from_millis(120)) {
                Ok(err_code) => {
                    log_audio(5, &format!("AAudio disconnected (code {err_code}), reopening..."));
                    while reconnect_rx.try_recv().is_ok() {}
                    active.close();
                    std::thread::sleep(std::time::Duration::from_millis(150));

                    // Never permanently kill the audio output loop on route changes or calls:
                    // keep retrying with capped backoff until reopened or shutdown is signaled.
                    let mut attempt: u32 = 0;
                    loop {
                        match shutdown_rx.try_recv() {
                            Ok(()) | Err(mpsc::TryRecvError::Disconnected) => return,
                            Err(mpsc::TryRecvError::Empty) => {}
                        }
                        let rate_hint = if attempt < 4 { Some(locked_rate) } else { None };
                        match open_best_stream(rate_hint, render.clone(), reconnect_tx.clone()) {
                            Ok(h) => {
                                log_audio(
                                    4,
                                    &format!(
                                        "AAudio reopened: rate={} ch={} fmt={}",
                                        h.sample_rate, h.channels, h.format
                                    ),
                                );
                                set_active_stream_format(h.sample_rate, h.format);
                                active = h;
                                break;
                            }
                            Err(e) => {
                                if attempt == 0 || attempt % 10 == 0 {
                                    log_audio(5, &format!("AAudio reopen attempt {attempt} failed: {e}"));
                                }
                                attempt = attempt.saturating_add(1);
                                let wait_ms = if attempt < 6 { 250 } else { 800 };
                                std::thread::sleep(std::time::Duration::from_millis(wait_ms));
                            }
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        active.close();
    }
}

#[cfg(target_os = "android")]
pub use ffi::run_aaudio_output_loop;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aaudio_constants_match_ndk30_header() {
        assert_eq!(AAUDIO_OK, 0);
        assert_eq!(AAUDIO_DIRECTION_OUTPUT, 0);
        assert_eq!(AAUDIO_FORMAT_PCM_I16, 1);
        assert_eq!(AAUDIO_FORMAT_PCM_FLOAT, 2);
        assert_eq!(AAUDIO_SHARING_MODE_SHARED, 1);
        assert_eq!(AAUDIO_PERFORMANCE_MODE_NONE, 10);
        assert_eq!(AAUDIO_CALLBACK_RESULT_CONTINUE, 0);
        assert_eq!(AAUDIO_CALLBACK_RESULT_STOP, 1);
        assert_eq!(AAUDIO_ERROR_DISCONNECTED, -899);
    }

    #[test]
    fn f32_to_i16_conversion_clamps_and_sanitizes() {
        assert_eq!(f32_to_i16_sample(0.0), 0);
        assert_eq!(f32_to_i16_sample(1.0), i16::MAX);
        assert_eq!(f32_to_i16_sample(2.5), i16::MAX);
        assert_eq!(f32_to_i16_sample(-1.0), i16::MIN);
        assert_eq!(f32_to_i16_sample(-2.5), i16::MIN);
        assert_eq!(f32_to_i16_sample(f32::NAN), 0);
        assert_eq!(f32_to_i16_sample(f32::INFINITY), 0);
        assert!((f32_to_i16_sample(0.5) - 16384).abs() <= 1);
    }

    #[test]
    fn reported_output_device_updates_and_dedupes() {
        set_reported_output_device("Pixel Buds Pro", "bluetooth");
        set_reported_output_device("Pixel Buds Pro", "bluetooth");
        let (active, list) = output_device_info();
        assert_eq!(active, "Pixel Buds Pro");
        assert_eq!(active_device_kind(), "bluetooth");
        assert_eq!(list.iter().filter(|d| *d == "Pixel Buds Pro").count(), 1);
    }
}
