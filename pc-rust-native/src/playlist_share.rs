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
const SONG_PREFIX: &str = "FRFSG1:";
pub const SHARE_PAGE_URL: &str = "https://zaxdroo.github.io/FRF-Music/share/";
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

fn track_to_shared_song(t: &Track) -> SharedSong {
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
}

fn encode_json_body(json: &[u8]) -> String {
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    if enc.write_all(json).is_ok() {
        if let Ok(compressed) = enc.finish() {
            return format!("z{}", URL_SAFE_NO_PAD.encode(compressed));
        }
    }
    format!("p{}", URL_SAFE_NO_PAD.encode(json))
}

fn decode_body_bytes(body: &str) -> Option<Vec<u8>> {
    if body.len() < 2 {
        return None;
    }
    let (mode, encoded) = body.split_at(1);
    let raw_bytes = URL_SAFE_NO_PAD.decode(encoded.trim_end_matches('=')).ok()?;
    match mode {
        "z" => {
            let mut dec = DeflateDecoder::new(&raw_bytes[..]);
            let mut out = Vec::new();
            dec.read_to_end(&mut out).ok()?;
            Some(out)
        }
        "p" => Some(raw_bytes),
        _ => None,
    }
}

pub fn encode_song_share_code(track: &Track) -> String {
    let song = track_to_shared_song(track);
    let json = serde_json::to_vec(&song).unwrap_or_default();
    format!("{SONG_PREFIX}{}", encode_json_body(&json))
}

pub fn song_share_url(track: &Track) -> String {
    let code = encode_song_share_code(track);
    let body = code.strip_prefix(SONG_PREFIX).unwrap_or(&code);
    format!("{SHARE_PAGE_URL}#s={body}")
}

pub fn playlist_share_url(name: &str, tracks: &[Track]) -> String {
    let code = encode_share_code(name, tracks);
    let body = code.strip_prefix(PREFIX).unwrap_or(&code);
    format!("{SHARE_PAGE_URL}#p={body}")
}

pub fn is_frf_share_link(text: &str) -> bool {
    let s = text.trim();
    let lower = s.to_ascii_lowercase();
    lower.starts_with("frfmusic://")
        || lower.starts_with("https://zaxdroo.github.io/frf-music/share/")
        || lower.starts_with("http://zaxdroo.github.io/frf-music/share/")
}

fn extract_hash_param<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let marker = format!("#{key}=");
    let pos = text.find(&marker)?;
    let rest = &text[pos + marker.len()..];
    let body = rest.split(['&', ' ', '\r', '\n', '\t']).next()?.trim();
    (!body.is_empty()).then_some(body)
}

pub fn decode_song_share_code(text: &str) -> Option<SharedSong> {
    let body = if let Some(b) = extract_hash_param(text, "s") {
        b.strip_prefix(SONG_PREFIX).unwrap_or(b)
    } else if let Some(idx) = text.find(SONG_PREFIX) {
        text[idx + SONG_PREFIX.len()..]
            .trim()
            .split_whitespace()
            .next()?
    } else {
        return None;
    };
    let json_bytes = decode_body_bytes(body)?;
    let s: SharedSong = serde_json::from_slice(&json_bytes).ok()?;
    let title = s.t.trim();
    if title.is_empty() {
        return None;
    }
    Some(SharedSong {
        id: s.id.filter(|id| is_valid_yt_id(id)),
        t: title.to_string(),
        a: s.a.trim().to_string(),
        d: s.d,
    })
}

pub fn encode_share_code(name: &str, tracks: &[Track]) -> String {
    let songs: Vec<SharedSong> = tracks.iter().take(MAX_SONGS).map(track_to_shared_song).collect();
    let payload = WirePlaylist {
        n: name.trim().to_string(),
        s: songs,
    };
    let json = serde_json::to_vec(&payload).unwrap_or_default();
    format!("{PREFIX}{}", encode_json_body(&json))
}

pub fn decode_share_code(text: &str) -> Option<SharedPlaylist> {
    let body = if let Some(b) = extract_hash_param(text, "p") {
        b.strip_prefix(PREFIX).unwrap_or(b)
    } else if let Some(idx) = text.find(PREFIX) {
        text[idx + PREFIX.len()..].trim().split_whitespace().next()?
    } else {
        return None;
    };
    let json_bytes = decode_body_bytes(body)?;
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
    if let Some(song) = decode_song_share_code(trimmed) {
        let name = if song.a.is_empty() {
            song.t.clone()
        } else {
            format!("{} — {}", song.t, song.a)
        };
        return Some((
            SharedPlaylist {
                name,
                songs: vec![song],
            },
            "song",
        ));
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
    fetch_spotify_import_with_meta(client, text)
        .await
        .map(|(pl, trunc, _)| (pl, trunc))
}

pub async fn fetch_spotify_import_with_meta(
    client: &reqwest::Client,
    text: &str,
) -> Result<(SharedPlaylist, bool, String), String> {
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
    let source_tag = format!("spotify:{kind}:{id}");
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
        .map(clean_spotify_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Spotify Playlist".to_string());

    let mut songs = Vec::new();
    if kind == "track" {
        let subtitle = entity
            .get("subtitle")
            .and_then(|v| v.as_str())
            .map(clean_spotify_text)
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
            let Some(raw_t) = item.get("title").and_then(|v| v.as_str()) else {
                continue;
            };
            let t = clean_spotify_text(raw_t);
            if t.is_empty() {
                continue;
            }
            let a = item
                .get("subtitle")
                .and_then(|v| v.as_str())
                .map(clean_spotify_text)
                .unwrap_or_default();
            let dur_ms = item.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
            songs.push(SharedSong {
                id: None,
                t,
                a,
                d: (dur_ms > 0).then(|| dur_ms / 1000),
            });
        }
    }
    if songs.is_empty() {
        return Err("This Spotify link had no readable tracks.".into());
    }
    let maybe_truncated = kind == "playlist" && songs.len() >= 100;
    Ok((SharedPlaylist { name: title, songs }, maybe_truncated, source_tag))
}

fn clean_spotify_text(s: &str) -> String {
    s.replace('\u{00a0}', " ")
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{201c}', '\u{201d}'], "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Strips soundtrack suffixes, remaster tags, and featured-artist clauses for cleaner matching.
pub fn clean_song_title_for_match(title: &str) -> String {
    let mut s = clean_spotify_text(title);
    for sep in [" - ", " — ", " – "] {
        if let Some((head, tail)) = s.split_once(sep) {
            let tl = tail.to_ascii_lowercase();
            let drop_tail = tl.starts_with("from ")
                || tl.starts_with("remaster")
                || tl.contains("remaster")
                || tl.starts_with("bonus track")
                || tl.starts_with("single version")
                || tl.starts_with("album version")
                || tl.starts_with("original mix")
                || tl.starts_with("feat.")
                || tl.starts_with("ft.")
                || tl.starts_with("with ");
            if drop_tail && !head.trim().is_empty() {
                s = head.trim().to_string();
                break;
            }
        }
    }
    // Drop parenthetical/bracketed feat., remaster, or soundtrack annotations while keeping core title.
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '(' || ch == '[' {
            let close = if ch == '(' { ')' } else { ']' };
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == close) {
                let inner: String = chars[i + 1..i + 1 + rel].iter().collect();
                let il = inner.to_ascii_lowercase();
                let strip = il.starts_with("feat.")
                    || il.starts_with("feat ")
                    || il.starts_with("ft.")
                    || il.starts_with("ft ")
                    || il.starts_with("with ")
                    || il.starts_with("from ")
                    || il.contains("remaster")
                    || il.contains("explicit")
                    || il.contains("bonus track");
                if strip {
                    i += rel + 2;
                    continue;
                }
            }
        }
        out.push(ch);
        i += 1;
    }
    let cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        s
    } else {
        cleaned
    }
}

pub fn split_artists_for_match(artists: &str) -> Vec<String> {
    let norm = clean_spotify_text(artists).replace(" feat. ", ",").replace(" ft. ", ",");
    let mut out = Vec::new();
    for part in norm.split([',', ';', '&']) {
        let p = part.trim();
        if !p.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(p)) {
            out.push(p.to_string());
        }
    }
    out
}

pub fn spotify_search_query(song: &SharedSong) -> String {
    let title = clean_song_title_for_match(&song.t);
    let primary = split_artists_for_match(&song.a)
        .into_iter()
        .next()
        .unwrap_or_default();
    if primary.is_empty() {
        title
    } else {
        format!("{title} {primary}")
    }
}

pub fn spotify_fallback_query(song: &SharedSong) -> String {
    let raw_t = clean_spotify_text(&song.t);
    let primary = split_artists_for_match(&song.a)
        .into_iter()
        .next()
        .unwrap_or_default();
    if primary.is_empty() {
        raw_t
    } else {
        format!("{raw_t} {primary}")
    }
}

fn norm_tokens(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in clean_spotify_text(s).chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn norm_phrase(s: &str) -> String {
    norm_tokens(s).join(" ")
}

fn token_overlap_ratio(needle: &[String], hay: &[String]) -> f32 {
    if needle.is_empty() || hay.is_empty() {
        return 0.0;
    }
    let hits = needle.iter().filter(|t| hay.contains(t)).count();
    hits as f32 / needle.len() as f32
}

/// Scores how accurately a YouTube Music candidate matches a Spotify/CSV/text track entry.
pub fn score_track_match(song: &SharedSong, cand: &Track) -> i32 {
    let mut score = 0i32;

    let want_title_clean = norm_phrase(&clean_song_title_for_match(&song.t));
    let want_title_raw = norm_phrase(&song.t);
    let cand_title_clean = norm_phrase(&clean_song_title_for_match(&cand.title));
    let cand_title_raw = norm_phrase(&cand.title);

    let want_tokens = norm_tokens(&clean_song_title_for_match(&song.t));
    let cand_tokens = norm_tokens(&cand.title);
    let title_cov = token_overlap_ratio(&want_tokens, &cand_tokens);
    let rev_cov = token_overlap_ratio(&cand_tokens, &want_tokens);

    if !want_title_clean.is_empty() && cand_title_clean == want_title_clean {
        score += 60;
    } else if !want_title_raw.is_empty() && cand_title_raw == want_title_raw {
        score += 65;
    } else if title_cov >= 0.99 && rev_cov >= 0.55 {
        score += 45;
    } else if title_cov >= 0.75 {
        score += 28;
    } else if title_cov >= 0.5 {
        score += 10;
    } else {
        score -= 40;
    }

    // Artist matching across comma/ampersand-separated Spotify artists.
    let want_artists = split_artists_for_match(&song.a);
    let cand_artist_norm = norm_phrase(&cand.artist);
    let cand_combined = format!("{cand_artist_norm} {cand_title_raw}");
    if !want_artists.is_empty() {
        let primary_tokens = norm_tokens(&want_artists[0]);
        let cand_artist_tokens = norm_tokens(&cand.artist);
        let primary_hit = !primary_tokens.is_empty()
            && (cand_artist_norm.contains(&primary_tokens.join(" "))
                || token_overlap_ratio(&primary_tokens, &cand_artist_tokens) >= 0.6);
        let any_hit = want_artists.iter().any(|a| {
            let ap = norm_phrase(a);
            !ap.is_empty() && cand_combined.contains(&ap)
        });
        if primary_hit {
            score += 40;
        } else if any_hit {
            score += 22;
        } else {
            score -= 35;
        }
    }

    // Duration proximity is the strongest guard against wrong edits, loops, and snippets.
    if let Some(want_dur) = song.d.filter(|&d| d > 0) {
        if cand.duration > 0.0 {
            let diff = (cand.duration - want_dur as f64).abs();
            if diff <= 3.0 {
                score += 40;
            } else if diff <= 8.0 {
                score += 24;
            } else if diff <= 15.0 {
                score += 8;
            } else if diff > 75.0 {
                score -= 60;
            } else if diff > 30.0 {
                score -= 25;
            }
        }
    }

    // Reject unwanted variants when they were NOT requested in the original song title.
    let want_low = clean_spotify_text(&song.t).to_ascii_lowercase();
    let cand_low = clean_spotify_text(&cand.title).to_ascii_lowercase();
    const VARIANT_PENALTIES: &[(&str, i32)] = &[
        ("karaoke", 60),
        ("instrumental", 55),
        ("nightcore", 60),
        ("slowed", 55),
        ("sped up", 55),
        ("8d audio", 55),
        ("bass boosted", 45),
        ("reverb", 45),
        ("tribute", 55),
        ("cover", 45),
        ("lullaby", 55),
        ("piano version", 45),
        ("guitar version", 45),
        ("tutorial", 60),
        ("reaction", 60),
        ("remix", 40),
        ("acoustic", 35),
        ("live", 35),
        ("concert", 40),
        ("extended", 28),
        ("demo", 30),
    ];
    for &(kw, pen) in VARIANT_PENALTIES {
        if cand_low.contains(kw) && !want_low.contains(kw) {
            // Avoid penalizing legitimate titles containing "live" inside e.g. "Alive" or "Deliver".
            let word_match = if kw == "live" || kw == "cover" || kw == "demo" {
                norm_tokens(&cand_low).iter().any(|t| t == kw)
            } else {
                true
            };
            if word_match {
                score -= pen;
            }
        }
    }

    score
}

pub fn pick_best_track_match(song: &SharedSong, candidates: &[Track]) -> Option<(Track, i32)> {
    candidates
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            // Small tie-break preferring YouTube Music's higher-ranked result when scores tie.
            let s = score_track_match(song, c);
            (c, s, std::cmp::Reverse(idx))
        })
        .max_by_key(|&(_, s, rev_idx)| (s, rev_idx))
        .map(|(c, s, _)| (c.clone(), s))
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

        let song_url = song_share_url(&tracks[0]);
        assert!(song_url.starts_with("https://zaxdroo.github.io/FRF-Music/share/#s=z"));
        assert!(is_frf_share_link(&song_url));
        let ds = decode_song_share_code(&song_url).expect("song url should decode");
        assert_eq!(ds.id.as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(ds.t, "Never Gonna Give You Up");
        assert_eq!(ds.a, "Rick Astley");
        assert_eq!(ds.d, Some(213));

        let pl_url = playlist_share_url("80s Classics", &tracks);
        assert!(pl_url.starts_with("https://zaxdroo.github.io/FRF-Music/share/#p=z"));
        let dp = decode_share_code(&pl_url).expect("playlist url should decode");
        assert_eq!(dp.name, "80s Classics");
        assert_eq!(dp.songs.len(), 1);
        assert!(decode_share_code(&pl_url.replace(SHARE_PAGE_URL, "frfmusic://share")).is_some());
        assert!(is_frf_share_link("frfmusic://share#p=zabc"));
        let (_, kind) = parse_import_text(&song_url, "Default").expect("import song link");
        assert_eq!(kind, "song");
    }

    #[test]
    fn spotify_matching_cleans_queries_and_rejects_wrong_versions() {
        let song = SharedSong {
            id: None,
            t: "Blinding Lights - 2020 Remaster".into(),
            a: "The Weeknd,\u{00a0}Max Martin".into(),
            d: Some(200),
        };
        assert_eq!(spotify_search_query(&song), "Blinding Lights The Weeknd");

        let movie_song = SharedSong {
            id: None,
            t: "The End Of The World - From \u{201c}Avengers: Doomsday\u{201d}".into(),
            a: "SIENNA SPIRO".into(),
            d: Some(171),
        };
        assert_eq!(
            spotify_search_query(&movie_song),
            "The End Of The World SIENNA SPIRO"
        );

        let mk = |id: &str, title: &str, artist: &str, dur: f64| Track {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            duration: dur,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(id.into()),
            genre: None,
            added_at: 0,
        };
        let candidates = vec![
            mk("bad1", "Blinding Lights (Slowed + Reverb)", "Random Edits", 240.0),
            mk("bad2", "Blinding Lights Karaoke", "Sing King", 202.0),
            mk("good", "Blinding Lights", "The Weeknd", 201.0),
        ];
        let (best, score) = pick_best_track_match(&song, &candidates).expect("match");
        assert_eq!(best.id, "good");
        assert!(score >= 100, "expected strong match score, got {score}");

        // Should not penalize legitimate words like "Alive" containing substring "live".
        let alive = SharedSong {
            id: None,
            t: "Alive".into(),
            a: "Sia".into(),
            d: Some(263),
        };
        let s_alive = score_track_match(&alive, &mk("a1", "Alive", "Sia", 263.0));
        let s_live = score_track_match(&alive, &mk("a2", "Alive (Live)", "Sia", 263.0));
        assert!(s_alive > s_live);
    }
}
