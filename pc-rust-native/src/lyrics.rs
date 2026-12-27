use serde::Deserialize;
use serde_json::Value;
use std::time::Duration;

const MAX_LENGTH_GAP: f64 = 8.0;
const GOOD_LENGTH_GAP: f64 = 3.0;

#[derive(Debug, Clone)]
pub struct LyricWord {
    pub time_sec: f64,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct LyricLine {
    pub time_sec: Option<f64>,
    pub text: String,
    pub words: Vec<LyricWord>,
    pub end_sec: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct LyricsCandidate {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: Option<f64>,
    pub synced: bool,
    pub raw: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibRecord {
    track_name: Option<String>,
    name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

#[derive(Clone)]
struct Candidate {
    synced: Option<String>,
    plain: Option<String>,
    gap: f64,
    length_known: bool,
}

pub fn clean_song_title(title: &str) -> (String, String) {
    let mut cleaned = String::with_capacity(title.len());
    let mut skip_paren = 0i32;
    let mut skip_brack = 0i32;
    let noise = [
        "official",
        "music",
        "video",
        "audio",
        "lyric",
        "visualizer",
        "explicit",
        "hd",
        "4k",
        "remaster",
        "version",
    ];
    let mut buf = String::new();
    let mut in_paren = false;
    let mut in_brack = false;

    for ch in title.chars() {
        if ch == '(' && !in_brack {
            if !in_paren {
                in_paren = true;
                buf.clear();
            }
            skip_paren += 1;
        } else if ch == ')' && in_paren {
            skip_paren -= 1;
            if skip_paren <= 0 {
                in_paren = false;
                let low = buf.to_ascii_lowercase();
                if !noise.iter().any(|w| low.contains(w)) && !buf.trim().is_empty() {
                    cleaned.push('(');
                    cleaned.push_str(&buf);
                    cleaned.push(')');
                }
            }
        } else if ch == '[' && !in_paren {
            if !in_brack {
                in_brack = true;
                buf.clear();
            }
            skip_brack += 1;
        } else if ch == ']' && in_brack {
            skip_brack -= 1;
            if skip_brack <= 0 {
                in_brack = false;
                let low = buf.to_ascii_lowercase();
                if !noise.iter().any(|w| low.contains(w)) && !buf.trim().is_empty() {
                    cleaned.push('[');
                    cleaned.push_str(&buf);
                    cleaned.push(']');
                }
            }
        } else if in_paren || in_brack {
            buf.push(ch);
        } else {
            cleaned.push(ch);
        }
    }

    let mut base = cleaned.trim().to_string();
    let mut artist_from_title = String::new();
    if let Some((left, right)) = base.split_once(" - ") {
        artist_from_title = left.trim().to_string();
        base = right.trim().to_string();
    }
    for marker in [" feat. ", " ft. ", " featuring ", " (feat.", " (ft."] {
        if let Some(idx) = base.to_ascii_lowercase().find(marker) {
            base.truncate(idx);
        }
    }
    let final_title = base.trim().to_string();
    (
        if final_title.is_empty() {
            title.trim().to_string()
        } else {
            final_title
        },
        artist_from_title,
    )
}

fn norm_cmp(s: &str) -> String {
    // Strip parenthetical / bracketed qualifiers before normalizing
    let mut stripped = String::with_capacity(s.len());
    let mut depth_p = 0i32;
    let mut depth_b = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => {
                depth_p += 1;
                stripped.push(' ');
            }
            ')' if depth_p > 0 => depth_p -= 1,
            '[' => {
                depth_b += 1;
                stripped.push(' ');
            }
            ']' if depth_b > 0 => depth_b -= 1,
            _ if depth_p == 0 && depth_b == 0 => stripped.push(ch),
            _ => {}
        }
    }
    stripped
        .chars()
        .filter(|&c| c != '\'' && c != '’' && c != '`')
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_artists(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lowered = s
        .replace(" feat. ", ",")
        .replace(" Feat. ", ",")
        .replace(" FEAT. ", ",")
        .replace(" ft. ", ",")
        .replace(" Ft. ", ",")
        .replace(" FT. ", ",")
        .replace(" feat ", ",")
        .replace(" ft ", ",")
        .replace(" and ", ",")
        .replace(" AND ", ",")
        .replace(" x ", ",")
        .replace(" X ", ",");
    for part in lowered.split([',', '&', '×']) {
        let n = norm_cmp(part);
        if !n.is_empty() {
            out.push(n);
        }
    }
    out
}

fn primary_artist(artist: &str) -> String {
    let mut first = artist.trim().to_string();
    for sep in [",", "&", " feat. ", " ft. ", " Feat. ", " Ft. ", " featuring "] {
        if let Some(idx) = first.find(sep) {
            first.truncate(idx);
        }
    }
    first.trim().to_string()
}

pub fn same_title(candidate: &str, wanted: &str) -> bool {
    let a = norm_cmp(candidate);
    let b = norm_cmp(wanted);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let (short, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    let sc = short.chars().count();
    let lc = long.chars().count();
    sc >= 4 && long.contains(short.as_str()) && (sc as f32 / lc.max(1) as f32) >= 0.6
}

pub fn same_artist(candidate: &str, wanted: &str) -> bool {
    if wanted.trim().is_empty() {
        return true;
    }
    let a = norm_cmp(candidate);
    if a.is_empty() {
        return true;
    }
    let parts = split_artists(wanted);
    if parts.is_empty() {
        return true;
    }
    parts.iter().any(|w| a.contains(w.as_str()) || w.contains(a.as_str()))
}

fn has_other_version_tag(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    for kw in [
        "live",
        "remix",
        "instrumental",
        "acoustic",
        "sped up",
        "spedup",
        "slowed",
        "karaoke",
        "cover",
        "demo",
        "remaster",
        "version",
        "edit",
        "mix",
    ] {
        // Word-boundary check so e.g. "Alive" doesn't match "live"
        for (idx, _) in low.match_indices(kw) {
            let before_ok = idx == 0
                || !low[..idx]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric());
            let after_idx = idx + kw.len();
            let after_ok = after_idx >= low.len()
                || !low[after_idx..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric());
            if before_ok && after_ok {
                return true;
            }
        }
    }
    false
}

fn usable(s: Option<&str>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| v.len() > 10)
}

fn to_candidate(synced: Option<&str>, plain: Option<&str>, rec_dur: Option<f64>, target_dur: f64) -> Candidate {
    let rd = rec_dur.unwrap_or(0.0);
    let length_known = target_dur > 1.0 && rd > 1.0;
    Candidate {
        synced: usable(synced),
        plain: usable(plain),
        gap: if length_known { (rd - target_dur).abs() } else { 0.0 },
        length_known,
    }
}

fn pick_best(candidates: &[Candidate]) -> (Option<Candidate>, Option<String>) {
    let mut timed: Vec<&Candidate> = candidates
        .iter()
        .filter(|c| c.synced.is_some() && (!c.length_known || c.gap <= MAX_LENGTH_GAP))
        .collect();
    timed.sort_by(|a, b| a.gap.total_cmp(&b.gap));
    let synced = timed.first().cloned().cloned();
    let plain = candidates.iter().find_map(|c| c.plain.clone());
    (synced, plain)
}

fn parse_time_tag(tag: &str) -> Option<f64> {
    let (m_str, s_str) = tag.split_once(':')?;
    let m: f64 = m_str.trim().parse().ok()?;
    let (sec_part, frac_part) = match s_str.trim().split_once('.') {
        Some((s, f)) => (s, Some(f)),
        None => (s_str.trim(), None),
    };
    let s: f64 = sec_part.parse().ok()?;
    let ms = match frac_part {
        Some(f) => {
            let digits: String = f.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
            let padded = format!("{digits:0<3}");
            padded.parse::<f64>().unwrap_or(0.0) / 1000.0
        }
        None => 0.0,
    };
    Some(m * 60.0 + s + ms)
}

fn parse_enhanced_words(rest: &str) -> (String, Vec<LyricWord>, Option<f64>) {
    if !rest.contains('<') {
        let clean = rest.split_whitespace().collect::<Vec<_>>().join(" ");
        return (clean, Vec::new(), None);
    }
    let mut words: Vec<LyricWord> = Vec::new();
    let mut end_sec: Option<f64> = None;
    let mut plain_buf = String::with_capacity(rest.len());

    let bytes = rest.as_bytes();
    let mut i = 0usize;
    let mut pending_time: Option<f64> = None;
    let mut chunk_start = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_close) = rest[i + 1..].find('>') {
                let tag = &rest[i + 1..i + 1 + rel_close];
                if let Some(at) = parse_time_tag(tag) {
                    // Flush segment between previous tag and this one
                    let seg = &rest[chunk_start..i];
                    if let Some(pt) = pending_time {
                        if !seg.trim().is_empty() {
                            words.push(LyricWord {
                                time_sec: pt,
                                text: seg.to_string(),
                            });
                        } else if !seg.is_empty() {
                            if let Some(last) = words.last_mut() {
                                last.text.push_str(seg);
                            }
                        }
                    }
                    plain_buf.push_str(seg);
                    pending_time = Some(at);
                    i = i + 1 + rel_close + 1;
                    chunk_start = i;
                    continue;
                }
            }
        }
        i += 1;
    }

    let tail = &rest[chunk_start..];
    plain_buf.push_str(tail);
    if let Some(pt) = pending_time {
        if !tail.trim().is_empty() {
            words.push(LyricWord {
                time_sec: pt,
                text: tail.to_string(),
            });
        } else {
            end_sec = Some(pt);
        }
    }

    let text = plain_buf.split_whitespace().collect::<Vec<_>>().join(" ");
    (text, words, end_sec)
}

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut synced = Vec::new();
    let mut plain = Vec::new();
    let mut global_offset_sec = 0.0_f64;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut rest = trimmed;
        let mut stamps = Vec::new();
        while let Some(open) = rest.strip_prefix('[') {
            let Some(close_idx) = open.find(']') else {
                break;
            };
            let tag = &open[..close_idx];
            if let Some(sec) = parse_time_tag(tag) {
                stamps.push(sec);
                rest = &open[close_idx + 1..];
            } else {
                if let Some((k, v)) = tag.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("offset") {
                        if let Ok(ms) = v.trim().parse::<f64>() {
                            global_offset_sec = ms / 1000.0;
                        }
                    }
                    if k.chars().next().is_some_and(|c| c.is_alphabetic()) {
                        rest = "";
                    }
                }
                break;
            }
        }
        if !stamps.is_empty() {
            let (text, mut words, mut end_sec) = parse_enhanced_words(rest);
            if !text.is_empty() {
                if global_offset_sec.abs() > 0.001 {
                    for w in &mut words {
                        w.time_sec = (w.time_sec - global_offset_sec).max(0.0);
                    }
                    if let Some(ref mut e) = end_sec {
                        *e = (*e - global_offset_sec).max(0.0);
                    }
                }
                for t in stamps {
                    synced.push(LyricLine {
                        time_sec: Some((t - global_offset_sec).max(0.0)),
                        text: text.clone(),
                        words: words.clone(),
                        end_sec,
                    });
                }
            }
        } else {
            let clean = rest.trim().to_string();
            if !clean.is_empty() {
                plain.push(LyricLine {
                    time_sec: None,
                    text: clean,
                    words: Vec::new(),
                    end_sec: None,
                });
            }
        }
    }
    if !synced.is_empty() {
        synced.sort_by(|a, b| a.time_sec.unwrap_or(0.0).total_cmp(&b.time_sec.unwrap_or(0.0)));
        return synced;
    }
    plain
}

pub fn has_word_timings(lines: &[LyricLine]) -> bool {
    lines.iter().any(|l| !l.words.is_empty())
}

pub fn has_synced_timings(lines: &[LyricLine]) -> bool {
    lines.iter().any(|l| l.time_sec.is_some())
}

pub fn active_line_index(lines: &[LyricLine], sec: f64) -> Option<usize> {
    let mut active = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some(t) = line.time_sec {
            if sec >= t {
                active = Some(i);
            } else {
                break;
            }
        }
    }
    active
}

pub fn word_end(line: &LyricLine, word_idx: usize, next_line: Option<&LyricLine>) -> f64 {
    if let Some(nw) = line.words.get(word_idx + 1) {
        return nw.time_sec;
    }
    if let Some(end) = line.end_sec {
        return end;
    }
    if let Some(nt) = next_line.and_then(|l| l.time_sec) {
        return nt;
    }
    line.words
        .get(word_idx)
        .map(|w| w.time_sec + 0.6)
        .unwrap_or(0.6)
}

pub fn word_progress(
    line: &LyricLine,
    word_idx: usize,
    next_line: Option<&LyricLine>,
    now: f64,
) -> f32 {
    let Some(w) = line.words.get(word_idx) else {
        return 0.0;
    };
    if now <= w.time_sec {
        return 0.0;
    }
    let end = word_end(line, word_idx, next_line);
    ((now - w.time_sec) / (end - w.time_sec).max(0.05)).clamp(0.0, 1.0) as f32
}

pub fn line_progress(line: &LyricLine, next_line: Option<&LyricLine>, now: f64) -> f32 {
    let Some(start) = line.time_sec else {
        return 0.0;
    };
    if now <= start {
        return 0.0;
    }
    if !line.words.is_empty() {
        let total: f64 = line
            .words
            .iter()
            .map(|w| w.text.chars().count().max(1) as f64)
            .sum::<f64>()
            .max(1.0);
        let mut done = 0.0;
        for (i, w) in line.words.iter().enumerate() {
            let len = w.text.chars().count().max(1) as f64;
            let end = word_end(line, i, next_line);
            if now >= end {
                done += len;
                continue;
            }
            if now > w.time_sec {
                done += len * ((now - w.time_sec) / (end - w.time_sec).max(0.05)).clamp(0.0, 1.0);
            }
            break;
        }
        return (done / total).clamp(0.0, 1.0) as f32;
    }
    let gap = next_line.and_then(|n| n.time_sec).unwrap_or(start + 5.0) - start;
    let word_count = line.text.split_whitespace().count().max(1) as f64;
    let pace = (word_count * 0.3 + 0.6).max(1.2);
    let span = (gap * 0.9).min(pace).max(0.4);
    ((now - start) / span).clamp(0.0, 1.0) as f32
}

pub fn strip_lrc_timestamps(lines: &[LyricLine]) -> String {
    lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_lrc_ms(ms: u64) -> String {
    let total = ms as f64 / 1000.0;
    let m = (total / 60.0).floor() as u64;
    let s = total - (m as f64 * 60.0);
    format!("{m:02}:{s:06.3}")
}

/// Converts NetEase Cloud Music word-timed `yrc` lines (`[start,len](wStart,wLen,0)word...`)
/// into enhanced LRC (`[mm:ss.xxx]<mm:ss.xxx>word...<mm:ss.xxx>`), matching `src/utils/lyrics.ts`.
pub fn yrc_to_lrc(yrc: &str) -> Option<String> {
    let credit_prefixes = [
        "作词", "作曲", "编曲", "制作人", "词", "曲", "混音", "录音", "監製", "编辑",
    ];
    let mut out = Vec::new();
    for raw in yrc.lines() {
        let trimmed = raw.trim();
        let Some(rest) = trimmed.strip_prefix('[') else {
            continue;
        };
        let Some(close_br) = rest.find(']') else {
            continue;
        };
        let head = &rest[..close_br];
        let Some((s_str, l_str)) = head.split_once(',') else {
            continue;
        };
        let (Ok(start), Ok(len)) = (s_str.parse::<u64>(), l_str.parse::<u64>()) else {
            continue;
        };
        let mut cur = &rest[close_br + 1..];
        let mut body = String::new();
        let mut plain = String::new();

        while let Some(open_p) = cur.find('(') {
            let after_open = &cur[open_p + 1..];
            let Some(close_p) = after_open.find(')') else {
                break;
            };
            let meta = &after_open[..close_p];
            let nums: Vec<&str> = meta.split(',').collect();
            if nums.len() >= 2 {
                if let Ok(w_start) = nums[0].parse::<u64>() {
                    let after_meta = &after_open[close_p + 1..];
                    // Word text runs up to the next '(' followed by digits,digits,digits)
                    let next_word = find_next_yrc_tuple(after_meta).unwrap_or(after_meta.len());
                    let w_text = after_meta[..next_word].replace(['<', '>'], "");
                    if !w_text.is_empty() {
                        body.push('<');
                        body.push_str(&format_lrc_ms(w_start));
                        body.push('>');
                        body.push_str(&w_text);
                        plain.push_str(&w_text);
                    }
                    cur = &after_meta[next_word..];
                    continue;
                }
            }
            cur = &after_open[close_p + 1..];
        }

        let plain_trim = plain.trim();
        if plain_trim.is_empty() {
            continue;
        }
        let is_credit = credit_prefixes.iter().any(|p| {
            plain_trim.strip_prefix(p).is_some_and(|after| {
                let a = after.trim_start();
                a.starts_with(':') || a.starts_with('：')
            })
        });
        if is_credit {
            continue;
        }
        out.push(format!(
            "[{}]{}<{}>",
            format_lrc_ms(start),
            body,
            format_lrc_ms(start.saturating_add(len))
        ));
    }
    if out.len() >= 3 {
        Some(out.join("\n"))
    } else {
        None
    }
}

fn find_next_yrc_tuple(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            if let Some(rel_close) = s[i + 1..].find(')') {
                let inner = &s[i + 1..i + 1 + rel_close];
                let parts: Vec<&str> = inner.split(',').collect();
                if parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

async fn netease_word_lyrics(
    client: &reqwest::Client,
    title: &str,
    artist: &str,
    duration_sec: f64,
) -> Option<Candidate> {
    let first_artist = primary_artist(artist);
    let q = format!("{title} {first_artist}").trim().to_string();
    if q.is_empty() {
        return None;
    }
    let resp = tokio::time::timeout(
        Duration::from_secs(5),
        client
            .get("https://music.163.com/api/search/get")
            .query(&[("s", q.as_str()), ("type", "1"), ("limit", "12")])
            .header("Origin", "https://music.163.com")
            .header("Referer", "https://music.163.com/")
            .send(),
    )
    .await
    .ok()?
    .ok()?;
    let data = resp.json::<Value>().await.ok()?;
    let songs = data.pointer("/result/songs")?.as_array()?;
    let wants_other = has_other_version_tag(title);

    let mut matches: Vec<(u64, Candidate)> = Vec::new();
    for s in songs {
        let id = s.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        if id == 0 {
            continue;
        }
        let name = s.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let artists_joined = s
            .get("artists")
            .or_else(|| s.get("ar"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| a.get("name").and_then(|n| n.as_str()))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        if !same_title(name, title) || !same_artist(&artists_joined, artist) {
            continue;
        }
        if !wants_other && has_other_version_tag(name) {
            continue;
        }
        let dur_ms = s
            .get("duration")
            .or_else(|| s.get("dt"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let cand = to_candidate(None, None, Some(dur_ms / 1000.0), duration_sec);
        if cand.length_known && cand.gap > MAX_LENGTH_GAP {
            continue;
        }
        matches.push((id, cand));
    }
    matches.sort_by(|a, b| a.1.gap.total_cmp(&b.1.gap));
    matches.truncate(3);

    for (song_id, mut cand) in matches {
        let Ok(Ok(lresp)) = tokio::time::timeout(
            Duration::from_secs(4),
            client
                .get("https://music.163.com/api/song/lyric/v1")
                .query(&[
                    ("id", song_id.to_string()),
                    ("lv", "-1".into()),
                    ("yv", "-1".into()),
                ])
                .header("Origin", "https://music.163.com")
                .header("Referer", "https://music.163.com/")
                .send(),
        )
        .await
        else {
            continue;
        };
        let Ok(ldata) = lresp.json::<Value>().await else {
            continue;
        };
        if let Some(yrc) = ldata.pointer("/yrc/lyric").and_then(|v| v.as_str()) {
            if let Some(enhanced) = yrc_to_lrc(yrc) {
                cand.synced = Some(enhanced);
                return Some(cand);
            }
        }
    }
    None
}

async fn lrclib_get(
    client: &reqwest::Client,
    track_name: &str,
    artist_name: &str,
    duration_sec: f64,
) -> Vec<Candidate> {
    if track_name.is_empty() {
        return Vec::new();
    }
    let mut req = client
        .get("https://lrclib.net/api/get")
        .query(&[("track_name", track_name)]);
    if !artist_name.is_empty() {
        req = req.query(&[("artist_name", artist_name)]);
    }
    if duration_sec > 1.0 {
        req = req.query(&[("duration", duration_sec.round().to_string())]);
    }
    let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(5), req.send()).await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(rec) = resp.json::<LrcLibRecord>().await else {
        return Vec::new();
    };
    let c = to_candidate(
        rec.synced_lyrics.as_deref(),
        rec.plain_lyrics.as_deref(),
        rec.duration,
        duration_sec,
    );
    if c.synced.is_some() || c.plain.is_some() {
        vec![c]
    } else {
        Vec::new()
    }
}

async fn lrclib_search(
    client: &reqwest::Client,
    query: Option<&str>,
    wanted_title: &str,
    wanted_artist: &str,
    duration_sec: f64,
) -> Vec<Candidate> {
    let mut req = client.get("https://lrclib.net/api/search");
    if let Some(q) = query {
        if q.trim().is_empty() {
            return Vec::new();
        }
        req = req.query(&[("q", q.trim())]);
    } else {
        if wanted_title.is_empty() {
            return Vec::new();
        }
        req = req.query(&[("track_name", wanted_title)]);
        if !wanted_artist.is_empty() {
            req = req.query(&[("artist_name", wanted_artist)]);
        }
    }
    let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(5), req.send()).await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(records) = resp.json::<Vec<LrcLibRecord>>().await else {
        return Vec::new();
    };
    records
        .into_iter()
        .filter(|r| {
            let rt = r
                .track_name
                .as_deref()
                .or(r.name.as_deref())
                .unwrap_or("");
            let ra = r.artist_name.as_deref().unwrap_or("");
            same_title(rt, wanted_title) && same_artist(ra, wanted_artist)
        })
        .map(|r| {
            to_candidate(
                r.synced_lyrics.as_deref(),
                r.plain_lyrics.as_deref(),
                r.duration,
                duration_sec,
            )
        })
        .collect()
}

async fn fetch_from_lyrist(client: &reqwest::Client, title: &str, artist: &str) -> Option<String> {
    let seg = if artist.is_empty() {
        url_seg(title)
    } else {
        format!("{}/{}", url_seg(title), url_seg(artist))
    };
    let url = format!("https://lyrist.vercel.app/api/{seg}");
    let resp = tokio::time::timeout(Duration::from_secs(5), client.get(&url).send())
        .await
        .ok()?
        .ok()?;
    let data = resp.json::<Value>().await.ok()?;
    usable(data.get("lyrics").and_then(|v| v.as_str()))
}

async fn fetch_from_ovh(client: &reqwest::Client, title: &str, artist: &str) -> Option<String> {
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    let url = format!(
        "https://api.lyrics.ovh/v1/{}/{}",
        url_seg(artist),
        url_seg(title)
    );
    let resp = tokio::time::timeout(Duration::from_secs(5), client.get(&url).send())
        .await
        .ok()?
        .ok()?;
    let data = resp.json::<Value>().await.ok()?;
    usable(data.get("lyrics").and_then(|v| v.as_str()))
}

fn url_seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub async fn fetch_lyrics(
    client: &reqwest::Client,
    title: &str,
    artist: &str,
    duration_sec: f64,
) -> Option<String> {
    if title.trim().is_empty() {
        return None;
    }
    let (clean_t, fallback_artist) = clean_song_title(title);
    let clean_a = if artist.trim().is_empty()
        || artist.eq_ignore_ascii_case("YouTube Artist")
        || artist.eq_ignore_ascii_case("Unknown Artist")
    {
        fallback_artist
    } else {
        artist.trim().to_string()
    };
    let first_a = primary_artist(&clean_a);
    let target_dur = if duration_sec > 1.0 && (duration_sec - 200.0).abs() > 0.1 {
        duration_sec
    } else {
        0.0
    };

    // Run NetEase word-by-word lookup in parallel with the LRCLIB accuracy cascade
    let netease_fut = netease_word_lyrics(client, &clean_t, &clean_a, target_dur);
    let lrclib_fut = async {
        let mut best: Option<Candidate> = None;
        let mut plain: Option<String> = None;
        let q1 = format!("{clean_t} {first_a}").trim().to_string();

        for step in 0..4 {
            let cands = match step {
                0 => lrclib_get(client, &clean_t, &first_a, target_dur).await,
                1 => lrclib_search(client, None, &clean_t, &clean_a, target_dur).await,
                2 => lrclib_search(client, Some(&q1), &clean_t, &clean_a, target_dur).await,
                _ => lrclib_search(client, Some(title), &clean_t, &clean_a, target_dur).await,
            };
            let (s, p) = pick_best(&cands);
            if plain.is_none() {
                plain = p;
            }
            if let Some(sc) = s {
                if best.as_ref().is_none_or(|b| sc.gap < b.gap) {
                    best = Some(sc);
                }
            }
            if let Some(ref b) = best {
                if !b.length_known || b.gap <= GOOD_LENGTH_GAP {
                    break;
                }
            }
        }
        (best, plain)
    };

    let (word_cand, (best_lrc, plain_lrc)) = tokio::join!(netease_fut, lrclib_fut);

    // Prefer word-by-word timing when it matches this recording's duration
    if let Some(wc) = word_cand {
        let wins = !wc.length_known
            || wc.gap <= GOOD_LENGTH_GAP
            || best_lrc.as_ref().is_none_or(|b| wc.gap <= b.gap);
        if wins {
            if let Some(s) = wc.synced {
                return Some(s);
            }
        }
    }
    if let Some(b) = best_lrc {
        if let Some(s) = b.synced {
            return Some(s);
        }
    }
    if let Some(p) = plain_lrc {
        return Some(p);
    }

    // Plain-text fallbacks (Lyrist / Genius, then lyrics.ovh)
    if let Some(p) = fetch_from_lyrist(client, &clean_t, &clean_a).await {
        return Some(p);
    }
    if let Some(p) = fetch_from_ovh(client, &clean_t, &clean_a).await {
        return Some(p);
    }
    None
}

pub fn offline_lyrics_path(data_dir: &std::path::Path, title: &str, artist: &str) -> std::path::PathBuf {
    let key = format!("{}::{}", norm_cmp(title), norm_cmp(artist));
    let mut h: u64 = 14695981039346656037;
    for b in key.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    data_dir.join("offline_lyrics").join(format!("{h:016x}.lrc"))
}

pub fn load_offline_lyrics(data_dir: &std::path::Path, title: &str, artist: &str) -> Option<String> {
    let path = offline_lyrics_path(data_dir, title, artist);
    std::fs::read_to_string(path).ok().filter(|s| s.trim().len() > 10)
}

pub fn save_offline_lyrics(data_dir: &std::path::Path, title: &str, artist: &str, lrc: &str) {
    if lrc.trim().len() <= 10 {
        return;
    }
    let path = offline_lyrics_path(data_dir, title, artist);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, lrc);
}

pub fn delete_offline_lyrics(data_dir: &std::path::Path, title: &str, artist: &str) {
    let path = offline_lyrics_path(data_dir, title, artist);
    let _ = std::fs::remove_file(path);
}

/// Converts parsed `LyricLine`s back into `.lrc` (or plain) text for the custom lyrics editor.
pub fn serialize_lines_to_lrc(lines: &[LyricLine]) -> String {
    let mut out = String::new();
    for line in lines {
        if let Some(t) = line.time_sec {
            let mins = (t / 60.0).floor() as u64;
            let secs = t - (mins as f64) * 60.0;
            out.push_str(&format!("[{:02}:{:05.2}] {}\n", mins, secs.max(0.0), line.text));
        } else {
            out.push_str(&line.text);
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

/// Queries LRCLIB for alternate lyrics versions so users can manually pick the exact recording
/// (e.g. album cut vs radio edit vs remix) when auto-matching picks the wrong version.
pub async fn search_lyrics_candidates(
    client: &reqwest::Client,
    query: &str,
    target_duration: f64,
) -> Vec<LyricsCandidate> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let Ok(resp) = tokio::time::timeout(
        Duration::from_secs(7),
        client
            .get("https://lrclib.net/api/search")
            .query(&[("q", q)])
            .send(),
    )
    .await
    else {
        return Vec::new();
    };
    let Ok(resp) = resp else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(records) = resp.json::<Vec<LrcLibRecord>>().await else {
        return Vec::new();
    };

    let mut out: Vec<LyricsCandidate> = records
        .into_iter()
        .filter_map(|r| {
            let synced_raw = r.synced_lyrics.filter(|s| s.trim().len() > 10);
            let plain_raw = r.plain_lyrics.filter(|s| s.trim().len() > 10);
            let (synced, raw) = match (synced_raw, plain_raw) {
                (Some(s), _) => (true, s),
                (None, Some(p)) => (false, p),
                (None, None) => return None,
            };
            let title = r
                .track_name
                .or(r.name)
                .unwrap_or_else(|| "Unknown Track".into());
            let artist = r.artist_name.unwrap_or_else(|| "Unknown Artist".into());
            let album = r.album_name.unwrap_or_default();
            Some(LyricsCandidate {
                title,
                artist,
                album,
                duration_sec: r.duration,
                synced,
                raw,
            })
        })
        .collect();

    // Rank synced versions first, then closest to live track duration
    out.sort_by(|a, b| {
        b.synced.cmp(&a.synced).then_with(|| {
            let da = if target_duration > 1.0 {
                a.duration_sec.map(|d| (d - target_duration).abs()).unwrap_or(999.0)
            } else {
                0.0
            };
            let db = if target_duration > 1.0 {
                b.duration_sec.map(|d| (d - target_duration).abs()).unwrap_or(999.0)
            } else {
                0.0
            };
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    out.truncate(20);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc_and_cleans_title() {
        let (t, a) = clean_song_title("Drake - God's Plan (Official Video)");
        assert_eq!(t, "God's Plan");
        assert_eq!(a, "Drake");

        let lines = parse_lrc("[00:12.50] First line\n[00:18.00] Second line");
        assert_eq!(lines.len(), 2);
        assert_eq!(active_line_index(&lines, 13.0), Some(0));
        assert_eq!(active_line_index(&lines, 19.0), Some(1));
    }

    #[test]
    fn parses_enhanced_word_lrc_and_yrc() {
        let yrc = "[1000,2000](1000,500,0)Hello (1500,1500,0)world\n\
                   [3200,1500](3200,700,0)Second (3900,800,0)line\n\
                   [5000,1000](5000,1000,0)Third\n\
                   [0,500](0,500,0)作词 : Test Writer";
        let lrc = yrc_to_lrc(yrc).expect("should convert yrc");
        assert!(!lrc.contains("作词"));
        let parsed = parse_lrc(&lrc);
        assert_eq!(parsed.len(), 3);
        assert!(has_word_timings(&parsed));
        assert_eq!(parsed[0].text, "Hello world");
        assert_eq!(parsed[0].words.len(), 2);
        assert!(word_progress(&parsed[0], 0, parsed.get(1), 1.25) > 0.4);
        assert_eq!(word_progress(&parsed[0], 1, parsed.get(1), 1.25), 0.0);
        assert!(word_progress(&parsed[0], 1, parsed.get(1), 2.25) > 0.4);
    }

    #[test]
    fn strict_title_and_artist_matching() {
        assert!(!same_title("I Will Always Love You", "I"));
        assert!(same_title("God's Plan (Remastered)", "God's Plan"));
        assert!(same_artist("Drake", "Drake, Future"));
        assert!(has_other_version_tag("Song (Sped Up)"));
        assert!(!has_other_version_tag("Stayin' Alive"));
    }

    #[test]
    fn offline_lyrics_roundtrip_and_key_normalization() {
        let dir = std::env::temp_dir().join(format!("frf_lyrics_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p1 = offline_lyrics_path(&dir, "God's Plan", "Drake");
        let p2 = offline_lyrics_path(&dir, "gods plan", "DRAKE");
        assert_eq!(p1, p2);
        let sample = "[00:10.00] First line\n[00:15.00] Second line";
        save_offline_lyrics(&dir, "God's Plan", "Drake", sample);
        assert_eq!(load_offline_lyrics(&dir, "gods plan", "DRAKE").as_deref(), Some(sample));
        let parsed = parse_lrc(sample);
        let serialized = serialize_lines_to_lrc(&parsed);
        assert!(serialized.contains("[00:10.00] First line"));
        assert!(serialized.contains("[00:15.00] Second line"));
        delete_offline_lyrics(&dir, "God's Plan", "Drake");
        assert_eq!(load_offline_lyrics(&dir, "God's Plan", "Drake"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
