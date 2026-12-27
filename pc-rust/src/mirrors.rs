use crate::models::ResolvedAudio;
use crate::storage::{now_ms, Store};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

const MIRROR_DOWN_MS: u64 = 30 * 60 * 1000;
const MIRROR_REFUSING_MS: u64 = 10 * 60 * 1000;
pub const DEFAULT_WEB_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/127.0.0.0 Safari/537.36";

const INVIDIOUS_BASES: &[&str] = &[
    "https://invidious.f5.si/api/v1",
    "https://inv.nadeko.net/api/v1",
    "https://invidious.nerdvpn.de/api/v1",
    "https://invidious.private.coffee/api/v1",
    "https://yewtu.be/api/v1",
];

const PIPED_BASES: &[&str] = &[
    "https://pipedapi.kavin.rocks",
    "https://pipedapi.adminforge.de",
    "https://api.piped.private.coffee",
    "https://pipedapi.reallyaweso.me",
];

fn is_mirror_up(store: &Store, base: &str) -> bool {
    let now = now_ms();
    let guard = store.data.read().unwrap();
    guard.mirrors_down.get(base).map_or(true, |&until| until < now)
}

pub fn note_mirror_failure(store: &Store, base: &str, status: Option<u16>) {
    if let Some(code) = status {
        if code < 500 && code != 401 && code != 403 && code != 429 {
            return;
        }
    }
    let cooldown = if status.is_some() {
        MIRROR_REFUSING_MS
    } else {
        MIRROR_DOWN_MS
    };
    {
        let mut d = store.data.write().unwrap();
        d.mirrors_down.insert(base.to_string(), now_ms() + cooldown);
    }
}

async fn mirror_get_json(
    client: &reqwest::Client,
    store: &Store,
    base: &str,
    path: &str,
) -> Result<Value, String> {
    let url = format!("{base}{path}");
    let resp = match tokio::time::timeout(Duration::from_millis(2800), client.get(&url).send()).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            note_mirror_failure(store, base, None);
            return Err(e.to_string());
        }
        Err(_) => {
            note_mirror_failure(store, base, None);
            return Err("timeout".into());
        }
    };

    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        note_mirror_failure(store, base, Some(status));
        return Err(format!("HTTP {status}"));
    }

    let text = match resp.text().await {
        Ok(t) => t,
        Err(e) => {
            note_mirror_failure(store, base, None);
            return Err(e.to_string());
        }
    };
    if text.trim_start().starts_with('<') {
        note_mirror_failure(store, base, Some(502));
        return Err("HTML response instead of JSON".into());
    }
    serde_json::from_str(&text).map_err(|e| {
        note_mirror_failure(store, base, Some(502));
        e.to_string()
    })
}

fn pick_invidious_audio(data: &Value) -> Option<String> {
    let mut best_non_mp4: Option<(u64, String)> = None;
    for key in ["adaptiveFormats", "formatStreams"] {
        let Some(arr) = data.get(key).and_then(|v| v.as_array()) else {
            continue;
        };
        for f in arr {
            let Some(url) = f.get("url").and_then(|u| u.as_str()).filter(|u| !u.is_empty()) else {
                continue;
            };
            let mime = f
                .get("type")
                .or_else(|| f.get("mimeType"))
                .and_then(|m| m.as_str())
                .unwrap_or("");
            if !mime.starts_with("audio/") && !mime.contains("mp4") {
                continue;
            }
            let bitrate = f
                .get("bitrate")
                .and_then(|b| b.as_u64().or_else(|| b.as_str().and_then(|s| s.parse().ok())))
                .unwrap_or(0);
            if mime.contains("mp4") || mime.contains("mp4a") {
                return Some(url.to_string());
            }
            if !mime.contains("opus") {
                let replace = best_non_mp4.as_ref().map_or(true, |(b, _)| bitrate > *b);
                if replace {
                    best_non_mp4 = Some((bitrate, url.to_string()));
                }
            }
        }
    }
    best_non_mp4.map(|(_, u)| u)
}

fn pick_piped_audio(data: &Value) -> Option<String> {
    let streams = data.get("audioStreams")?.as_array()?;
    let mut best_mp4: Option<(u64, String)> = None;
    let mut best_other: Option<(u64, String)> = None;
    for s in streams {
        let Some(url) = s.get("url").and_then(|u| u.as_str()).filter(|u| !u.is_empty()) else {
            continue;
        };
        let mime = s.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
        let codec = s.get("codec").and_then(|v| v.as_str()).unwrap_or("");
        let bitrate = s.get("bitrate").and_then(|v| v.as_u64()).unwrap_or(0);
        if mime.contains("mp4") || codec.contains("mp4a") {
            if best_mp4.as_ref().map_or(true, |(b, _)| bitrate > *b) {
                best_mp4 = Some((bitrate, url.to_string()));
            }
        } else if !mime.contains("opus") && !codec.contains("opus") {
            if best_other.as_ref().map_or(true, |(b, _)| bitrate > *b) {
                best_other = Some((bitrate, url.to_string()));
            }
        }
    }
    best_mp4.or(best_other).map(|(_, u)| u)
}

/// Races all healthy Invidious & Piped mirrors concurrently; first usable stream wins.
pub async fn resolve_from_mirrors(
    client: &reqwest::Client,
    store: &Arc<Store>,
    youtube_id: &str,
) -> Option<ResolvedAudio> {
    let mut set = JoinSet::new();

    for &base in INVIDIOUS_BASES {
        if !is_mirror_up(store, base) {
            continue;
        }
        let c = client.clone();
        let st = store.clone();
        let vid = youtube_id.to_string();
        set.spawn(async move {
            let t0 = Instant::now();
            match mirror_get_json(&c, &st, base, &format!("/videos/{vid}?local=true")).await {
                Ok(data) => {
                    if let Some(url) = pick_invidious_audio(&data) {
                        let full_url = if url.starts_with('/') {
                            let root = base.trim_end_matches("/api/v1");
                            format!("{root}{url}")
                        } else {
                            url
                        };
                        st.record_health("Invidious mirror", true, t0.elapsed().as_millis() as u64, None);
                        return Some(ResolvedAudio {
                            url: full_url,
                            user_agent: DEFAULT_WEB_UA.into(),
                            source: format!("Invidious ({base})"),
                            loudness_db: None,
                            initial_chunk: None,
                            total_len: None,
                        });
                    }
                    None
                }
                Err(e) => {
                    st.record_health(
                        "Invidious mirror",
                        false,
                        t0.elapsed().as_millis() as u64,
                        Some(format!("{base}: {e}")),
                    );
                    None
                }
            }
        });
    }

    for &base in PIPED_BASES {
        if !is_mirror_up(store, base) {
            continue;
        }
        let c = client.clone();
        let st = store.clone();
        let vid = youtube_id.to_string();
        set.spawn(async move {
            let t0 = Instant::now();
            match mirror_get_json(&c, &st, base, &format!("/streams/{vid}")).await {
                Ok(data) => {
                    if let Some(url) = pick_piped_audio(&data) {
                        st.record_health("Piped mirror", true, t0.elapsed().as_millis() as u64, None);
                        return Some(ResolvedAudio {
                            url,
                            user_agent: DEFAULT_WEB_UA.into(),
                            source: format!("Piped ({base})"),
                            loudness_db: None,
                            initial_chunk: None,
                            total_len: None,
                        });
                    }
                    None
                }
                Err(e) => {
                    st.record_health(
                        "Piped mirror",
                        false,
                        t0.elapsed().as_millis() as u64,
                        Some(format!("{base}: {e}")),
                    );
                    None
                }
            }
        });
    }

    while let Some(res) = set.join_next().await {
        if let Ok(Some(audio)) = res {
            set.abort_all();
            return Some(audio);
        }
    }
    None
}
