use crate::models::Track;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Write};

const PREFIX: &str = "FRFPL1:";
const MAX_SONGS: usize = 1000;
const SPOTIFY_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedSong {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub t: String,
    pub a: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub d: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct SharedPlaylist {
    pub name: String,
    pub songs: Vec<SharedSong>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WirePlaylist {
    n: String,
    s: Vec<SharedSong>,
}

fn is_valid_yt_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn encode_share_code(name: &str, tracks: &[Track]) -> String {
    let songs: Vec<SharedSong> = tracks
        .iter()
        .take(MAX_SONGS)
        .map(|t| {
            let yt_id = t
                .youtube_id
                .as_deref()
                .filter(|id| is_valid_yt_id(id))
                .or_else(|| t.id.strip_prefix("yt-").filter(|id| is_valid_yt_id(id)))
                .map(|s| s.to_string());
            SharedSong {
                id: yt_id,
                t: t.title.clone(),
                a: t.artist.clone(),
                d: (t.duration > 0.0).then(|| t.duration.round() as u64),
            }
        })
        .collect();
    let payload = WirePlaylist {
        n: name.trim().to_string(),
        s: songs,
    };
    let json = serde_json::to_vec(&payload).unwrap_or_default();
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    if enc.write_all(&json).is_ok() {
        if let Ok(compressed) = enc.finish() {
            return format!("{PREFIX}z{}", URL_SAFE_NO_PAD.encode(compressed));
        }
    }
    format!("{PREFIX}p{}", URL_SAFE_NO_PAD.encode(json))
}

pub fn decode_share_code(text: &str) -> Option<SharedPlaylist> {
    let idx = text.find(PREFIX)?;
    let body = text[idx + PREFIX.len()..].trim().split_whitespace().next()?;
    if body.len() < 2 {
        return None;
    }
    let (mode, encoded) = body.split_at(1);
    let raw_bytes = URL_SAFE_NO_PAD.decode(encoded.trim_end_matches('=')).ok()?;
    let json_bytes = match mode {
        "z" => {
            let mut dec = DeflateDecoder::new(&raw_bytes[..]);
            let mut out = Vec::new();
            dec.read_to_end(&mut out).ok()?;
            out
        }
        "p" => raw_bytes,
        _ => return None,
    };
    let wire: WirePlaylist = serde_json::from_slice(&json_bytes).ok()?;
    let songs: Vec<SharedSong> = wire
        .s
        .into_iter()
        .take(MAX_SONGS)
        .filter(|s| !s.t.trim().is_empty())
        .map(|s| SharedSong {
            id: s.id.filter(|id| is_valid_yt_id(id)),
            t: s.t.trim().to_string(),
            a: s.a.trim().to_string(),
            d: s.d,
        })
        .collect();
    if songs.is_empty() {
        return None;
    }
    let name = wire.n.trim();
    Some(SharedPlaylist {
        name: if name.is_empty() {
            "Shared playlist".into()
        } else {
            name.to_string()
        },
        songs,
    })
}

pub fn share_message(name: &str, count: usize, code: &str) -> String {
    format!(
        "FRF Music playlist \"{name}\" ({count} songs). Paste this in FRF Music > Library > Import playlist:\n\n{code}"
    )
}

pub fn shared_song_to_direct_track(s: &SharedSong) -> Option<Track> {
    let vid = s.id.as_ref()?;
    Some(Track {
        id: format!("yt-{vid}"),
        title: s.t.clone(),
        artist: if s.a.is_empty() {
            "YouTube Artist".into()
        } else {
            s.a.clone()
        },
        album: "Imported".into(),
        duration: s.d.unwrap_or(200) as f64,
        url: String::new(),
        cover_url: Some(format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg")),
        is_local: Some(false),
        is_you_tube: Some(true),
        youtube_id: Some(vid.clone()),
        genre: None,
        added_at: 0,
    })
}

fn parse_csv_rows(text: &str) -> Vec<Vec<String>> {
    let src = text.trim_start_matches('\u{feff}');
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if quoted {
            if c == '"' {
                if chars.get(i + 1) == Some(&'"') {
                    cell.push('"');
                    i += 1;
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' {
            quoted = true;
        } else if c == ',' {
            row.push(cell);
            cell = String::new();
        } else if c == '\r' || c == '\n' {
            if c == '\r' && chars.get(i + 1) == Some(&'\n') {
                i += 1;
            }
            row.push(cell);
            cell = String::new();
            if row.iter().any(|x| !x.trim().is_empty()) {
                rows.push(row);
            }
            row = Vec::new();
        } else {
            cell.push(c);
        }
        i += 1;
    }
    row.push(cell);
    if row.iter().any(|x| !x.trim().is_empty()) {
        rows.push(row);
    }
    rows
}

pub fn songs_from_csv(text: &str) -> Vec<SharedSong> {
    let rows = parse_csv_rows(text);
    if rows.len() < 2 {
        return Vec::new();
    }
    let header: Vec<String> = rows[0].iter().map(|h| h.trim().to_ascii_lowercase()).collect();
    let find_col = |names: &[&str]| -> Option<usize> {
        names
            .iter()
            .find_map(|n| header.iter().position(|h| h == n))
    };
    let ti = find_col(&["track name", "track", "title", "song", "song name", "name"]);
    let ai = find_col(&[
        "artist name(s)",
        "artist names",
        "artist name",
        "artist",
        "artists",
        "author",
    ]);
    let di = find_col(&["duration (ms)", "duration_ms", "duration"]);
    let Some(t_col) = ti else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for r in rows.iter().skip(1).take(MAX_SONGS) {
        let title = r.get(t_col).map(|s| s.trim()).unwrap_or("");
        if title.is_empty() {
            continue;
        }
        let artist = ai
            .and_then(|idx| r.get(idx))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let dur = di.and_then(|idx| r.get(idx)).and_then(|s| {
            let n: f64 = s.trim().parse().ok()?;
            if n > 1000.0 {
                Some((n / 1000.0).round() as u64)
            } else {
                Some(n.round() as u64)
            }
        });
        out.push(SharedSong {
            id: None,
            t: title.to_string(),
            a: artist,
            d: dur,
        });
    }
    out
}

pub fn parse_import_text(text: &str, default_name: &str) -> Option<(SharedPlaylist, &'static str)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(pl) = decode_share_code(trimmed) {
        return Some((pl, "share"));
    }
    let csv_songs = songs_from_csv(trimmed);
    if !csv_songs.is_empty() {
        return Some((
            SharedPlaylist {
                name: default_name.trim().to_string(),
                songs: csv_songs,
            },
            "csv",
        ));
    }
    let mut line_songs = Vec::new();
    for raw_line in trimmed.lines().take(MAX_SONGS) {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("http://") || line.starts_with("https://") {
            continue;
        }
        let clean = line
            .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ')' || c == ' ')
            .trim();
        if clean.is_empty() {
            continue;
        }
        let (title, artist) = if let Some((a, b)) = clean.split_once(" - ") {
            (a.trim().to_string(), b.trim().to_string())
        } else if let Some((a, b)) = clean.split_once(" — ") {
            (a.trim().to_string(), b.trim().to_string())
        } else {
            (clean.to_string(), String::new())
        };
        line_songs.push(SharedSong {
            id: None,
            t: title,
            a: artist,
            d: None,
        });
    }
    if line_songs.is_empty() {
        None
    } else {
        Some((
            SharedPlaylist {
                name: default_name.trim().to_string(),
                songs: line_songs,
            },
            "lines",
        ))
    }
}

pub fn parse_spotify_link(text: &str) -> Option<(String, String)> {
    let lower = text.to_ascii_lowercase();
    for kind in ["playlist", "album", "track"] {
        let needle = format!("open.spotify.com/");
        if let Some(pos) = lower.find(&needle) {
            let after = &text[pos + needle.len()..];
            let marker = format!("{kind}/");
            if let Some(mpos) = after.to_ascii_lowercase().find(&marker) {
                let id_part = &after[mpos + marker.len()..];
                let id: String = id_part
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                if id.len() == 22 {
                    return Some((kind.to_string(), id));
                }
            }
        }
        let uri_needle = format!("spotify:{kind}:");
        if let Some(pos) = lower.find(&uri_needle) {
            let id_part = &text[pos + uri_needle.len()..];
            let id: String = id_part
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if id.len() == 22 {
                return Some((kind.to_string(), id));
            }
        }
    }
    None
}

pub fn looks_like_spotify(text: &str) -> bool {
    parse_spotify_link(text).is_some()
        || text.contains("spotify.link/")
        || text.contains("spoti.fi/")
}

pub async fn fetch_spotify_import(
    client: &reqwest::Client,
    text: &str,
) -> Result<(SharedPlaylist, bool), String> {
    let mut link = parse_spotify_link(text);
    if link.is_none() {
        if let Some(short) = text
            .split_whitespace()
            .find(|tok| tok.contains("spotify.link/") || tok.contains("spoti.fi/"))
        {
            let html = client
                .get(short)
                .header(reqwest::header::USER_AGENT, SPOTIFY_UA)
                .timeout(std::time::Duration::from_secs(12))
                .send()
                .await
                .map_err(|e| format!("Could not resolve Spotify short link: {e}"))?
                .text()
                .await
                .map_err(|e| format!("Failed reading Spotify redirect: {e}"))?;
            link = parse_spotify_link(&html);
        }
    }
    let Some((kind, id)) = link else {
        return Err("Not a recognized Spotify playlist, album, or track URL.".into());
    };
    let embed_url = format!("https://open.spotify.com/embed/{kind}/{id}");
    let html = client
        .get(&embed_url)
        .header(reqwest::header::USER_AGENT, SPOTIFY_UA)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Could not reach Spotify: {e}"))?
        .text()
        .await
        .map_err(|e| format!("Failed reading Spotify embed page: {e}"))?;

    let marker = r#"<script id="__NEXT_DATA__" type="application/json">"#;
    let start = html
        .find(marker)
        .ok_or_else(|| "Spotify did not return track metadata. Check that the link is public.".to_string())?
        + marker.len();
    let end = html[start..]
        .find("</script>")
        .ok_or_else(|| "Malformed Spotify embed response.".to_string())?;
    let root: Value =
        serde_json::from_str(&html[start..start + end]).map_err(|e| format!("JSON error: {e}"))?;
    let entity = root
        .pointer("/props/pageProps/state/data/entity")
        .ok_or_else(|| "Missing Spotify entity payload.".to_string())?;

    let title = entity
        .get("name")
        .or_else(|| entity.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("Spotify Playlist")
        .to_string();

    let mut songs = Vec::new();
    if kind == "track" {
        let subtitle = entity
            .get("subtitle")
            .and_then(|v| v.as_str())
            .map(|s| s.replace('\u{00a0}', " "))
            .unwrap_or_default();
        let dur_ms = entity.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
        songs.push(SharedSong {
            id: None,
            t: title.clone(),
            a: subtitle,
            d: (dur_ms > 0).then(|| dur_ms / 1000),
        });
    } else if let Some(list) = entity.get("trackList").and_then(|v| v.as_array()) {
        for item in list {
            let Some(t) = item.get("title").and_then(|v| v.as_str()) else {
                continue;
            };
            let a = item
                .get("subtitle")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .replace('\u{00a0}', " ")
                .trim()
                .to_string();
            let dur_ms = item.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
            songs.push(SharedSong {
                id: None,
                t: t.trim().to_string(),
                a,
                d: (dur_ms > 0).then(|| dur_ms / 1000),
            });
        }
    }
    if songs.is_empty() {
        return Err("This Spotify link had no readable tracks.".into());
    }
    let maybe_truncated = kind == "playlist" && songs.len() >= 100;
    Ok((SharedPlaylist { name: title, songs }, maybe_truncated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_code_and_csv_roundtrip() {
        let tracks = vec![Track {
            id: "yt-dQw4w9WgXcQ".into(),
            title: "Never Gonna Give You Up".into(),
            artist: "Rick Astley".into(),
            album: "Whenever You Need Somebody".into(),
            duration: 213.0,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some("dQw4w9WgXcQ".into()),
            genre: None,
            added_at: 0,
        }];
        let code = encode_share_code("80s Classics", &tracks);
        assert!(code.starts_with("FRFPL1:z"));
        let decoded = decode_share_code(&code).expect("should decode");
        assert_eq!(decoded.name, "80s Classics");
        assert_eq!(decoded.songs.len(), 1);
        assert_eq!(decoded.songs[0].id.as_deref(), Some("dQw4w9WgXcQ"));

        let csv = "\"Track Name\",\"Artist Name(s)\",\"Duration (ms)\"\n\"Blinding Lights\",\"The Weeknd\",200040\n";
        let parsed = songs_from_csv(csv);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].t, "Blinding Lights");
        assert_eq!(parsed[0].a, "The Weeknd");
        assert_eq!(parsed[0].d, Some(200));

        assert_eq!(
            parse_spotify_link("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=123"),
            Some(("playlist".into(), "37i9dQZF1DXcBWIGoYBM5M".into()))
        );
    }
}
