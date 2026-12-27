use crate::models::{Playlist, Track};
use crate::storage::{now_ms, PersistedData};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};

const PREFIX: &str = "FRFSYNC1";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncPlaylist {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desc: Option<String>,
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncLog {
    #[serde(default)]
    pub days: HashMap<String, u64>,
    #[serde(default)]
    pub artists: HashMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncData {
    pub v: u32,
    pub at: u64,
    #[serde(default)]
    pub tracks: HashMap<String, (String, String, u64)>,
    #[serde(default)]
    pub playlists: Vec<SyncPlaylist>,
    #[serde(default)]
    pub liked: Vec<String>,
    #[serde(default)]
    pub recent: Vec<String>,
    #[serde(default)]
    pub counts: HashMap<String, u64>,
    #[serde(default)]
    pub log: Option<SyncLog>,
    #[serde(default)]
    pub skipped: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct SyncSummary {
    pub playlists_new: usize,
    pub playlists_updated: usize,
    pub playlist_songs_added: usize,
    pub likes_added: usize,
    pub history_added: usize,
    pub counts_changed: usize,
    pub tracks_registered: usize,
}

fn is_yt_id(id: &str) -> Option<&str> {
    let vid = id.strip_prefix("yt-")?;
    if vid.len() == 11
        && vid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        Some(vid)
    } else {
        None
    }
}

pub fn build_sync_data(data: &PersistedData) -> SyncData {
    let mut known: HashMap<&str, &Track> = HashMap::new();
    for (k, t) in &data.track_store {
        known.insert(k.as_str(), t);
    }
    for t in &data.tracks {
        known.insert(t.id.as_str(), t);
    }
    for t in &data.recently_played {
        known.insert(t.id.as_str(), t);
    }

    let mut tracks_map: HashMap<String, (String, String, u64)> = HashMap::new();
    let mut skipped_ids = HashSet::new();

    let mut record = |id: &str| -> Option<String> {
        let Some(vid) = is_yt_id(id) else {
            skipped_ids.insert(id.to_string());
            return None;
        };
        if !tracks_map.contains_key(vid) {
            if let Some(t) = known.get(id) {
                if !t.title.is_empty() {
                    tracks_map.insert(
                        vid.to_string(),
                        (t.title.clone(), t.artist.clone(), t.duration.round() as u64),
                    );
                }
            }
        }
        Some(vid.to_string())
    };

    let playlists = data
        .playlists
        .iter()
        .filter_map(|pl| {
            let ids: Vec<String> = pl.track_ids.iter().filter_map(|id| record(id)).collect();
            if ids.is_empty() {
                None
            } else {
                Some(SyncPlaylist {
                    name: pl.name.clone(),
                    desc: pl.description.clone(),
                    ids,
                })
            }
        })
        .collect();

    let liked: Vec<String> = data.favorites.iter().filter_map(|id| record(id)).collect();
    let recent: Vec<String> = data
        .recently_played
        .iter()
        .take(50)
        .filter_map(|t| record(&t.id))
        .collect();

    let mut counts = HashMap::new();
    for (k, n) in &data.play_counts {
        if let Some(vid) = record(k) {
            counts.insert(vid, *n as u64);
        }
    }

    let mut sync_log = SyncLog::default();
    if let Some(stats) = data.settings.extra.get("listeningStats") {
        if let Some(dm) = stats.get("days").and_then(|v| v.as_object()) {
            for (k, v) in dm {
                if let Some(n) = v.as_u64() {
                    sync_log.days.insert(k.clone(), n);
                }
            }
        }
        if let Some(am) = stats.get("artists").and_then(|v| v.as_object()) {
            for (k, v) in am {
                if let Some(n) = v.as_u64() {
                    sync_log.artists.insert(k.clone(), n);
                }
            }
        }
    }

    SyncData {
        v: 1,
        at: now_ms(),
        tracks: tracks_map,
        playlists,
        liked,
        recent,
        counts,
        log: Some(sync_log),
        skipped: (!skipped_ids.is_empty()).then_some(skipped_ids.len()),
    }
}

pub fn encode_sync_code(sync: &SyncData) -> Result<String, String> {
    let json = serde_json::to_vec(sync).map_err(|e| e.to_string())?;
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    if enc.write_all(&json).is_ok() {
        if let Ok(compressed) = enc.finish() {
            return Ok(format!("{PREFIX}z{}", URL_SAFE_NO_PAD.encode(compressed)));
        }
    }
    Ok(format!("{PREFIX}p{}", URL_SAFE_NO_PAD.encode(json)))
}

pub fn parse_sync_input(raw: &str) -> Result<SyncData, String> {
    let trimmed = raw.trim();
    if let Some(idx) = trimmed.find(PREFIX) {
        let body = trimmed[idx + PREFIX.len()..]
            .trim()
            .split_whitespace()
            .next()
            .unwrap_or("");
        if body.len() < 2 {
            return Err("Incomplete FRFSYNC1 code.".into());
        }
        let (mode, encoded) = body.split_at(1);
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded.trim_end_matches('='))
            .map_err(|e| format!("Invalid base64 sync payload: {e}"))?;
        let json = match mode {
            "z" => {
                let mut dec = DeflateDecoder::new(&bytes[..]);
                let mut out = Vec::new();
                dec.read_to_end(&mut out)
                    .map_err(|e| format!("Failed decompressing sync payload: {e}"))?;
                out
            }
            "p" => bytes,
            _ => return Err("Unsupported sync code version.".into()),
        };
        serde_json::from_slice(&json).map_err(|e| format!("Invalid sync JSON: {e}"))
    } else {
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid sync JSON or FRFSYNC1 code: {e}"))
    }
}

pub fn merge_sync_into_data(data: &mut PersistedData, sync: &SyncData) -> SyncSummary {
    let mut summary = SyncSummary::default();
    let now = now_ms();

    for (vid, (title, artist, dur)) in &sync.tracks {
        let tid = format!("yt-{vid}");
        if !data.track_store.contains_key(&tid) {
            data.track_store.insert(
                tid.clone(),
                Track {
                    id: tid,
                    title: title.clone(),
                    artist: if artist.is_empty() {
                        "Unknown Artist".into()
                    } else {
                        artist.clone()
                    },
                    album: "Synced".into(),
                    duration: *dur as f64,
                    url: String::new(),
                    cover_url: Some(format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg")),
                    is_local: Some(false),
                    is_you_tube: Some(true),
                    youtube_id: Some(vid.clone()),
                    genre: None,
                    added_at: now,
                },
            );
            summary.tracks_registered += 1;
        }
    }

    for sp in &sync.playlists {
        if sp.ids.is_empty() {
            continue;
        }
        let incoming: Vec<String> = sp.ids.iter().map(|v| format!("yt-{v}")).collect();
        if let Some(existing) = data
            .playlists
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&sp.name))
        {
            let before = existing.track_ids.len();
            for tid in incoming {
                if !existing.track_ids.contains(&tid) {
                    existing.track_ids.push(tid);
                }
            }
            let added = existing.track_ids.len() - before;
            if added > 0 {
                summary.playlists_updated += 1;
                summary.playlist_songs_added += added;
            }
        } else {
            let pid = format!("pl-sync-{}-{}", now, data.playlists.len());
            summary.playlists_new += 1;
            summary.playlist_songs_added += incoming.len();
            data.playlists.push(Playlist {
                id: pid,
                name: sp.name.clone(),
                description: sp.desc.clone(),
                track_ids: incoming,
                created_at: now,
                cover_url: None,
            });
        }
    }

    for vid in sync.liked.iter().rev() {
        let tid = format!("yt-{vid}");
        if !data.favorites.contains(&tid) {
            data.favorites.insert(0, tid);
            summary.likes_added += 1;
        }
    }

    for vid in sync.recent.iter().rev() {
        let tid = format!("yt-{vid}");
        if !data.recently_played.iter().any(|x| x.id == tid) {
            if let Some(t) = data.track_store.get(&tid).cloned() {
                data.recently_played.insert(0, t);
                summary.history_added += 1;
            }
        }
    }
    data.recently_played.truncate(50);

    if !sync.counts.is_empty() {
        for (vid, cnt) in &sync.counts {
            let tid = format!("yt-{vid}");
            let cur = data.play_counts.get(&tid).copied().unwrap_or(0) as u64;
            if *cnt > cur {
                data.play_counts.insert(tid, (*cnt).min(u32::MAX as u64) as u32);
                summary.counts_changed += 1;
            }
        }
    }

    if let Some(ref slog) = sync.log {
        let entry = data
            .settings
            .extra
            .entry("listeningStats".into())
            .or_insert_with(|| serde_json::json!({ "days": {}, "artists": {} }));
        if let Some(obj) = entry.as_object_mut() {
            let days = obj.entry("days").or_insert_with(|| serde_json::json!({}));
            if let Some(dm) = days.as_object_mut() {
                for (d, sec) in &slog.days {
                    let cur = dm.get(d).and_then(|v| v.as_u64()).unwrap_or(0);
                    if *sec > cur {
                        dm.insert(d.clone(), serde_json::json!(sec));
                    }
                }
            }
            let arts = obj.entry("artists").or_insert_with(|| serde_json::json!({}));
            if let Some(am) = arts.as_object_mut() {
                for (a, sec) in &slog.artists {
                    let cur = am.get(a).and_then(|v| v.as_u64()).unwrap_or(0);
                    if *sec > cur {
                        am.insert(a.clone(), serde_json::json!(sec));
                    }
                }
            }
        }
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_encode_parse_and_merge_roundtrip() {
        let mut src = PersistedData::default();
        let tr = Track {
            id: "yt-abcDEF12345".into(),
            title: "Night Drive".into(),
            artist: "Synth Artist".into(),
            album: "Neon".into(),
            duration: 180.0,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some("abcDEF12345".into()),
            genre: None,
            added_at: 1,
        };
        src.track_store.insert(tr.id.clone(), tr);
        src.favorites.push("yt-abcDEF12345".into());
        src.playlists.push(Playlist {
            id: "pl-1".into(),
            name: "Late Night".into(),
            description: None,
            track_ids: vec!["yt-abcDEF12345".into()],
            created_at: 1,
            cover_url: None,
        });

        let sync = build_sync_data(&src);
        let code = encode_sync_code(&sync).expect("encode sync");
        assert!(code.starts_with("FRFSYNC1z"));
        let decoded = parse_sync_input(&code).expect("decode sync");

        let mut dst = PersistedData::default();
        let sum = merge_sync_into_data(&mut dst, &decoded);
        assert_eq!(sum.playlists_new, 1);
        assert_eq!(sum.likes_added, 1);
        assert_eq!(dst.playlists[0].name, "Late Night");
    }
}
