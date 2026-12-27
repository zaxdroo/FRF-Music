//! Interactive Live Browser Preview for FRF Music Pure-Rust Android UI (`412x915` mobile frame).
//!
//! Runs the exact `MobileApp` + `AndroidPlayer` + `YouTubeEngine` + `CoverCache` + `TouchEngine`
//! in an isolated temporary directory and exposes an interactive HTML5 viewer on
//! `http://127.0.0.1:5188/` (with side-by-side reference iframe support & live diagnostics).

use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2, ViewportId, ViewportInfo};
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use frf_music_android::android_host::{
    split_same_frame_tap, MobileUiRoot, TouchEngine, TOUCH_ACTION_DOWN, TOUCH_ACTION_MOVE,
    TOUCH_ACTION_UP,
};
use frf_music_android::android_platform::PlatformBridge;
use frf_music_android::android_player::start_android_runtime_and_player;
use frf_music_android::create_mobile_app;
use image::{ImageBuffer, Rgba};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const DP_W: u32 = 412;
const DP_H: u32 = 915;
const DENSITY: f32 = 2.0;
const PX_W: usize = (DP_W as f32 * DENSITY) as usize;
const PX_H: usize = (DP_H as f32 * DENSITY) as usize;

struct PreviewState {
    _rt: tokio::runtime::Runtime,
    platform: Arc<PlatformBridge>,
    player: Arc<frf_music_android::android_player::AndroidPlayer>,
    covers: Arc<frf_music_android::covers::CoverCache>,
    egui_ctx: Context,
    renderer: EguiSoftwareRender,
    app: Box<dyn MobileUiRoot>,
    touch: TouchEngine,
    pending_events: Vec<Event>,
    fb: Vec<[u8; 4]>,
    started_at: Instant,
    last_frame_at: Instant,
    last_render_ms: f32,
    frame_count: u64,
    repaint_needed: Arc<AtomicBool>,
}

impl PreviewState {
    fn new() -> Self {
        let root = std::env::temp_dir().join("frf-android-rust-preview");
        let _ = std::fs::create_dir_all(&root);
        let data_dir = root.join("data");
        let cache_dir = root.join("cache");
        let files_dir = root.join("files");
        let _ = std::fs::create_dir_all(&data_dir);
        let _ = std::fs::create_dir_all(&cache_dir);
        let _ = std::fs::create_dir_all(&files_dir);

        let platform = PlatformBridge::new(data_dir, cache_dir, files_dir, DENSITY);
        platform.set_surface_size_px(PX_W as i32, PX_H as i32);
        // Realistic modern Android phone safe-area insets (status bar 36dp, gesture bar 24dp)
        platform.set_insets_px((36.0 * DENSITY) as i32, (24.0 * DENSITY) as i32, 0, 0, 0);

        let (rt, player, covers) =
            start_android_runtime_and_player(platform.clone()).expect("init android player");

        let egui_ctx = Context::default();
        egui_ctx.set_pixels_per_point(DENSITY);
        let repaint_needed = Arc::new(AtomicBool::new(true));
        let rn = repaint_needed.clone();
        egui_ctx.set_request_repaint_callback(move |_| {
            rn.store(true, Ordering::Release);
        });
        player.bind_egui(egui_ctx.clone());

        let app = create_mobile_app(&egui_ctx, player.clone(), covers.clone(), platform.clone());
        let now = Instant::now();

        Self {
            _rt: rt,
            platform,
            player,
            covers,
            egui_ctx,
            renderer: EguiSoftwareRender::new(ColorFieldOrder::Rgba).with_caching(false),
            app,
            touch: TouchEngine::new(),
            pending_events: Vec::new(),
            fb: vec![[0, 0, 0, 255]; PX_W * PX_H],
            started_at: now,
            last_frame_at: now,
            last_render_ms: 0.0,
            frame_count: 0,
            repaint_needed,
        }
    }

    fn render_png(&mut self) -> Vec<u8> {
        let t0 = Instant::now();
        let dt = t0.duration_since(self.last_frame_at).as_secs_f32().clamp(0.008, 0.1);
        self.last_frame_at = t0;

        let widget_dragging = self.egui_ctx.egui_is_using_pointer();
        self.touch
            .step_frame(dt, widget_dragging, &mut self.pending_events);

        let insets = self.platform.insets();
        self.egui_ctx.set_pixels_per_point(DENSITY);
        self.covers.flush_uploads(&self.egui_ctx);

        let all_events = std::mem::take(&mut self.pending_events);
        let (first_events, maybe_second) = split_same_frame_tap(all_events);
        let elapsed_s = t0.duration_since(self.started_at).as_secs_f64();

        let make_raw = |ev: Vec<Event>, ts: f64| -> RawInput {
            let mut viewports = egui::ViewportIdMap::default();
            viewports.insert(
                ViewportId::ROOT,
                ViewportInfo {
                    native_pixels_per_point: Some(DENSITY),
                    focused: Some(true),
                    ..Default::default()
                },
            );
            RawInput {
                viewport_id: ViewportId::ROOT,
                viewports,
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(DP_W as f32, DP_H as f32),
                )),
                time: Some(ts),
                predicted_dt: dt,
                events: ev,
                ..Default::default()
            }
        };

        let mut full_output = self.egui_ctx.run_ui(make_raw(first_events, elapsed_s), |ui| {
            self.app.update(ui, insets);
        });
        if let Some(second_events) = maybe_second {
            let mut second_output = self
                .egui_ctx
                .run_ui(make_raw(second_events, elapsed_s + 0.002), |ui| {
                    self.app.update(ui, insets);
                });
            let mut merged_delta = full_output.textures_delta;
            merged_delta.append(std::mem::take(&mut second_output.textures_delta));
            second_output.textures_delta = merged_delta;
            full_output = second_output;
        }
        let clipped = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        self.fb.fill([0, 0, 0, 255]);
        let mut buf_ref = BufferMutRef::new(&mut self.fb, PX_W, PX_H);
        self.renderer.render(
            &mut buf_ref,
            &clipped,
            &full_output.textures_delta,
            full_output.pixels_per_point,
        );

        self.last_render_ms = t0.elapsed().as_secs_f32() * 1000.0;
        self.frame_count += 1;

        let raw_bytes: &[u8] = bytemuck::cast_slice(&self.fb);
        let img: ImageBuffer<Rgba<u8>, _> =
            ImageBuffer::from_raw(PX_W as u32, PX_H as u32, raw_bytes.to_vec()).unwrap();
        let mut png = Vec::with_capacity(256 * 1024);
        let mut cur = std::io::Cursor::new(&mut png);
        img.write_to(&mut cur, image::ImageFormat::Png).unwrap();
        png
    }

    fn diagnostics_json(&self) -> String {
        let snap = self.player.cached_snapshot();
        let (pos, dur) = self.player.live_timing(snap.duration);
        let stream_info = self
            .player
            .current_stream_info()
            .map(|i| i.detail_line())
            .unwrap_or_default();
        let stream_src = self.player.current_stream_source().unwrap_or_default();
        let health: Vec<serde_json::Value> = snap
            .health_events
            .iter()
            .rev()
            .take(12)
            .map(|ev| {
                serde_json::json!({
                    "ok": ev.ok,
                    "source": ev.source,
                    "ms": ev.ms,
                    "error": ev.error,
                })
            })
            .collect();
        let cur = snap.current_track.as_ref().map(|t| {
            serde_json::json!({
                "id": t.id,
                "title": t.title,
                "artist": t.artist,
                "youtubeId": t.youtube_id,
            })
        });
        serde_json::json!({
            "frameCount": self.frame_count,
            "lastRenderMs": (self.last_render_ms * 10.0).round() / 10.0,
            "repaintNeeded": self.repaint_needed.load(Ordering::Relaxed),
            "isPlaying": snap.is_playing,
            "isResolving": snap.is_resolving,
            "positionSec": (pos * 10.0).round() / 10.0,
            "durationSec": (dur * 10.0).round() / 10.0,
            "queueLen": snap.queue.len(),
            "currentTrack": cur,
            "downloadStatus": snap.download_status,
            "streamInfo": stream_info,
            "streamSource": stream_src,
            "health": health,
        })
        .to_string()
    }
}

const INDEX_HTML: &str = r#"<!doctype html>
<html>
<head>
<meta charset="utf-8"/>
<title>FRF Music — Pure-Rust Android vs Original Mobile Reference</title>
<style>
  body { margin:0; background:#0d0d12; color:#eef; font-family:system-ui,sans-serif; display:flex; gap:18px; padding:14px; align-items:flex-start; }
  .col { display:flex; flex-direction:column; align-items:center; gap:8px; }
  .label { font-size:13px; font-weight:700; letter-spacing:0.04em; color:#9ec5ff; text-transform:uppercase; }
  .phone { width:412px; height:915px; border-radius:26px; overflow:hidden; border:2px solid #2c2f44; box-shadow:0 16px 48px rgba(0,0,0,0.6); position:relative; background:#000; }
  #rustCanvas { width:412px; height:915px; display:block; cursor:pointer; user-select:none; }
  iframe { width:412px; height:915px; border:none; background:#000; }
  .controls { display:flex; gap:8px; flex-wrap:wrap; width:412px; }
  button { background:#1f2336; color:#fff; border:1px solid #3c4266; border-radius:8px; padding:6px 12px; cursor:pointer; font-size:12px; }
  button:hover { background:#2e3450; }
  input { background:#181b2a; color:#fff; border:1px solid #3c4266; border-radius:8px; padding:6px 10px; font-size:12px; flex:1; }
  pre { width:360px; max-height:860px; overflow:auto; background:#141622; border:1px solid #2b2e44; border-radius:12px; padding:12px; font-size:11.5px; line-height:1.45; white-space:pre-wrap; margin:0; }
</style>
</head>
<body>
  <div class="col">
    <div class="label">Pure-Rust Android UI (412×915)</div>
    <div class="phone">
      <img id="rustCanvas" draggable="false" />
    </div>
    <div class="controls">
      <button id="btnBack">Android Back</button>
      <button id="btnRefresh">Force Frame</button>
      <input id="txtSend" placeholder="Type text into focused Rust input..." />
      <button id="btnSend">Send + Enter</button>
    </div>
  </div>
  <div class="col">
    <div class="label">Original React Mobile Reference (412×915)</div>
    <div class="phone">
      <iframe src="http://127.0.0.1:5179/"></iframe>
    </div>
  </div>
  <div class="col">
    <div class="label">Live Rust Diagnostics</div>
    <pre id="diag">Loading...</pre>
  </div>
<script>
const img = document.getElementById('rustCanvas');
const diag = document.getElementById('diag');
let busy = false;
let down = false;
const D = 2.0;

async function refreshFrame() {
  if (busy) return;
  busy = true;
  try {
    const r = await fetch('/frame.png?t=' + Date.now());
    const blob = await r.blob();
    const url = URL.createObjectURL(blob);
    const old = img.dataset.blobUrl;
    img.src = url;
    img.dataset.blobUrl = url;
    if (old) URL.revokeObjectURL(old);
    const d = await (await fetch('/diag.json')).json();
    diag.textContent = JSON.stringify(d, null, 2);
  } catch (e) {
    diag.textContent = 'Err: ' + e;
  } finally {
    busy = false;
  }
}

async function sendTouch(action, ev) {
  const rect = img.getBoundingClientRect();
  const x = (ev.clientX - rect.left) * D;
  const y = (ev.clientY - rect.top) * D;
  await fetch('/touch', {
    method: 'POST',
    headers: {'Content-Type': 'application/json'},
    body: JSON.stringify({ action, x, y, t: Date.now() })
  });
  await refreshFrame();
}

img.addEventListener('pointerdown', async (e) => {
  down = true;
  img.setPointerCapture(e.pointerId);
  await sendTouch(0, e);
});
img.addEventListener('pointermove', async (e) => {
  if (!down) return;
  await sendTouch(2, e);
});
img.addEventListener('pointerup', async (e) => {
  if (!down) return;
  down = false;
  await sendTouch(1, e);
  setTimeout(refreshFrame, 120);
});
img.addEventListener('wheel', async (e) => {
  e.preventDefault();
  await fetch('/wheel', {
    method: 'POST',
    headers: {'Content-Type': 'application/json'},
    body: JSON.stringify({ dx: -e.deltaX * 0.8, dy: -e.deltaY * 0.8 })
  });
  await refreshFrame();
}, { passive: false });

document.getElementById('btnBack').onclick = async () => {
  await fetch('/back', { method: 'POST' });
  await refreshFrame();
};
document.getElementById('btnRefresh').onclick = refreshFrame;
document.getElementById('btnSend').onclick = async () => {
  const v = document.getElementById('txtSend').value;
  await fetch('/text', { method: 'POST', body: v });
  document.getElementById('txtSend').value = '';
  await refreshFrame();
  setTimeout(refreshFrame, 300);
};

refreshFrame();
setInterval(refreshFrame, 900);
</script>
</body>
</html>
"#;

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn handle_client(mut stream: TcpStream, state: &Arc<Mutex<PreviewState>>) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).is_err() || req_line.is_empty() {
        return;
    }
    let mut content_len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("Content-Length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; content_len.min(1024 * 1024)];
    if content_len > 0 {
        let _ = reader.read_exact(&mut body);
    }

    let parts: Vec<&str> = req_line.split_whitespace().collect();
    let method = parts.first().copied().unwrap_or("");
    let path = parts.get(1).copied().unwrap_or("/");
    let clean_path = path.split('?').next().unwrap_or(path);

    match (method, clean_path) {
        ("GET", "/") => respond(&mut stream, "200 OK", "text/html; charset=utf-8", INDEX_HTML.as_bytes()),
        ("GET", "/frame.png") => {
            let png = state.lock().unwrap().render_png();
            respond(&mut stream, "200 OK", "image/png", &png);
        }
        ("GET", "/diag.json") => {
            let js = state.lock().unwrap().diagnostics_json();
            respond(&mut stream, "200 OK", "application/json", js.as_bytes());
        }
        ("POST", "/touch") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
                let action = v.get("action").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                let x = v.get("x").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                let y = v.get("y").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                let t = v.get("t").and_then(|x| x.as_i64()).unwrap_or(0);
                let mut st = state.lock().unwrap();
                let mut evs = std::mem::take(&mut st.pending_events);
                st.touch.on_touch(action, 0, x, y, t, DENSITY, &mut evs);
                st.pending_events = evs;
                // Run a step immediately on DOWN so fast browser tap doesn't collapse DOWN+UP
                if action == TOUCH_ACTION_DOWN || action == TOUCH_ACTION_MOVE || action == TOUCH_ACTION_UP {
                    let _ = st.render_png();
                }
            }
            respond(&mut stream, "200 OK", "text/plain", b"ok");
        }
        ("POST", "/wheel") => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
                let dx = v.get("dx").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                let dy = v.get("dy").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                let mut st = state.lock().unwrap();
                st.pending_events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(dx, dy),
                    phase: egui::TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                });
            }
            respond(&mut stream, "200 OK", "text/plain", b"ok");
        }
        ("POST", "/back") => {
            let mut st = state.lock().unwrap();
            let _ = st.app.on_back_pressed();
            respond(&mut stream, "200 OK", "text/plain", b"ok");
        }
        ("POST", "/text") => {
            let txt = String::from_utf8_lossy(&body).to_string();
            let mut st = state.lock().unwrap();
            if !txt.is_empty() {
                st.pending_events.push(Event::Text(txt));
            }
            st.pending_events.push(Event::Key {
                key: Key::Enter,
                physical_key: Some(Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            st.pending_events.push(Event::Key {
                key: Key::Enter,
                physical_key: Some(Key::Enter),
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            respond(&mut stream, "200 OK", "text/plain", b"ok");
        }
        _ => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
    }
}

fn main() {
    let state = Arc::new(Mutex::new(PreviewState::new()));
    // Render 2 warm-up frames so initial Home layout + async fetches kick off cleanly
    {
        let mut st = state.lock().unwrap();
        let _ = st.render_png();
        let _ = st.render_png();
    }
    let listener = TcpListener::bind("127.0.0.1:5188").expect("bind 127.0.0.1:5188");
    println!("FRF Mobile Preview listening on http://127.0.0.1:5188/");
    for stream in listener.incoming().flatten() {
        handle_client(stream, &state);
    }
}
