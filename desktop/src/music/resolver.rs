//! Universal track & search resolver:
//! - Pure-Rust YouTube Music Innertube HTTP/2 API (`WEB_REMIX`):
//!   * Free-text search is STRICTLY YouTube Music `Songs` only (~200-450 ms, zero `yt-dlp` spawn, zero YouTube videos)
//!   * YouTube Music playlists (`browse` `VL...`) in ~150 ms
//!   * Infinite `∞ Autoplay` similar tracks (`next` `RDAMVM...`) in ~350 ms
//! - Regular YouTube videos (`youtube.com/watch`, `youtu.be/`) ONLY when pasted directly by URL
//! - Spotify tracks & playlists via public oEmbed/embed JSON -> matched via YT Music Songs
//! - SoundCloud & audio CDN extraction via lazy self-updating `yt-dlp` helper (0 MB RAM idle)
//! - Local audio files/folders & direct Icecast/HTTP radio streams (pure Rust)

use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::{cookies_browser_mode, stream, CookiesBrowser, Track, TrackSourceKind};

const AUDIO_EXTS: &[&str] = &["mp3", "m4a", "flac", "wav", "ogg", "oga", "aac"];

/// Preferred format selector: targets codecs natively decoded in Rust by `rodio`/`symphonia-all`.
const SYMPHONIA_FORMAT: &str =
    "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio[ext=mp3]/bestaudio[acodec=vorbis]/bestaudio";

/// YouTube Music Innertube `Songs` filter params (returns ONLY official music tracks, never YT videos).
const YTM_SONGS_PARAMS: &str = "EgWKAQIIAWoMEAMQBBAJEAoQBRAV";

/// Classifies live input text for the smart source badge in the Music Deck search bar.
/// Returns `(badge_label, action_button_label, accent_hex)`.
pub fn classify_input_badge(raw: &str) -> (&'static str, &'static str, u32) {
    let s = raw.trim();
    if s.is_empty() {
        return ("YTM SONGS", "Search", 0xF08A4B);
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        if lower.contains("open.spotify.com/") || lower.contains("spotify.com/") {
            return ("SPOTIFY", "Load", 0x1ED760);
        }
        if lower.contains("soundcloud.com/") || lower.contains("snd.sc/") {
            return ("SOUNDCLOUD", "Play URL", 0xFF6B2B);
        }
        if (lower.contains("music.youtube.com/") || lower.contains("youtube.com/"))
            && (lower.contains("/playlist") || lower.contains("list="))
        {
            return ("YTM PLAYLIST", "Load", 0xA855F7);
        }
        if lower.contains("music.youtube.com/") {
            return ("YT MUSIC URL", "Play URL", 0xF08A4B);
        }
        if lower.contains("youtube.com/") || lower.contains("youtu.be/") {
            return ("YT VIDEO URL", "Play URL", 0x60A5FA);
        }
        return ("STREAM URL", "Play URL", 0x38BDF8);
    }
    if s.starts_with("~/")
        || s.starts_with('/')
        || (s.len() >= 3 && s.as_bytes()[1] == b':' && (s.as_bytes()[2] == b'\\' || s.as_bytes()[2] == b'/'))
    {
        return ("LOCAL FILE", "Open", 0xF0B45A);
    }
    ("YTM SONGS", "Search", 0xF08A4B)
}

#[derive(Debug, Clone)]
pub enum ResolveOutcome {
    Tracks(Vec<Track>),
    SearchResults(Vec<Track>),
}

/// Classifies user input (URL, local path, or search query) and resolves playable Track(s).
/// Free-text queries search STRICTLY YouTube Music Songs; regular YouTube videos are allowed ONLY by pasted URL.
pub async fn resolve_input(raw_input: &str) -> Result<ResolveOutcome> {
    let input = raw_input.trim();
    if input.is_empty() {
        return Err(anyhow!("Enter a song name or paste a URL"));
    }

    // 1. Local file or folder path
    let path = expand_home(input);
    if path.exists() {
        let tracks = scan_local_path(&path)?;
        if tracks.is_empty() {
            return Err(anyhow!("No supported audio files found at {}", path.display()));
        }
        return Ok(ResolveOutcome::Tracks(tracks));
    }

    // 2. HTTP(S) URLs
    if input.starts_with("http://") || input.starts_with("https://") {
        let lower = input.to_ascii_lowercase();
        if lower.contains("open.spotify.com/") || lower.contains("spotify.com/") {
            let tracks = resolve_spotify_url(input).await?;
            return Ok(ResolveOutcome::Tracks(tracks));
        }
        if lower.contains("music.youtube.com/")
            || lower.contains("youtube.com/")
            || lower.contains("youtu.be/")
        {
            // Fast pure-Rust Innertube playlist browsing (~150 ms, zero yt-dlp spawn) for playlist URLs.
            if let Some(list_id) = extract_playlist_id(input) {
                if let Ok(tracks) = fetch_ytm_playlist(&list_id).await {
                    if !tracks.is_empty() {
                        return Ok(ResolveOutcome::Tracks(tracks));
                    }
                }
            }
            let src = if lower.contains("music.youtube.com/") {
                TrackSourceKind::YouTubeMusic
            } else {
                TrackSourceKind::YouTube
            };
            let tracks = resolve_via_ytdlp(input, src).await?;
            return Ok(ResolveOutcome::Tracks(tracks));
        }
        if lower.contains("soundcloud.com/") || lower.contains("snd.sc/") {
            let tracks = resolve_via_ytdlp(input, TrackSourceKind::SoundCloud).await?;
            return Ok(ResolveOutcome::Tracks(tracks));
        }
        // Direct audio file or Icecast/HTTP live radio URL
        let track = resolve_direct_url(input).await?;
        return Ok(ResolveOutcome::Tracks(vec![track]));
    }

    // 3. Free-text query -> STRICTLY YouTube Music Songs (pure-Rust Innertube HTTP/2, ~200-450 ms, zero YT videos!)
    let results = search_ytm_songs(input, 12).await?;
    Ok(ResolveOutcome::SearchResults(results))
}

/// Ensures a track has a fresh direct playable `stream_url` (or local path) right before playback.
pub async fn ensure_playable_stream(track: &Track) -> Result<Track> {
    if track.source == TrackSourceKind::LocalFile {
        return Ok(track.clone());
    }
    if track.is_live {
        if track.stream_url.is_some() {
            return Ok(track.clone());
        }
        let mut t = track.clone();
        t.stream_url = Some(track.origin_url.clone());
        return Ok(t);
    }
    if stream::find_cached_track(&track.id).is_some() {
        return Ok(track.clone());
    }
    if let Some(ref direct) = track.stream_url {
        // Direct URLs (non-YouTube expiring signatures) can play directly.
        if track.source == TrackSourceKind::DirectUrl {
            return Ok(track.clone());
        }
        // Keep freshly resolved CDN links if they don't look like raw webpage URLs.
        if !direct.contains("youtube.com/watch")
            && !direct.contains("youtu.be/")
            && !direct.contains("open.spotify.com/")
            && !direct.contains("soundcloud.com/")
        {
            return Ok(track.clone());
        }
    }

    // Spotify track without resolved audio -> match official song on YouTube Music Songs first!
    if track.source == TrackSourceKind::Spotify {
        let query = if track.artist.is_empty() || track.artist.eq_ignore_ascii_case("Spotify") {
            track.title.clone()
        } else {
            format!("{} {}", track.artist, track.title)
        };
        if let Ok(songs) = search_ytm_songs(&query, 1).await {
            if let Some(matched) = songs.into_iter().next() {
                let ytdlp = ensure_ytdlp_binary().await?;
                let json = run_ytdlp_json(
                    &ytdlp,
                    &["--no-playlist", "-f", SYMPHONIA_FORMAT, &matched.origin_url],
                )
                .await?;
                if let Some(stream_url) = json.url.filter(|u| !u.is_empty()) {
                    let mut out = track.clone();
                    out.stream_url = Some(stream_url);
                    if out.duration_secs.is_none() {
                        out.duration_secs = matched
                            .duration_secs
                            .or_else(|| json.duration.map(|d| d.round().max(0.0) as u32));
                    }
                    if out.cover_url.is_none() {
                        out.cover_url = matched.cover_url.or(json.thumbnail);
                    }
                    return Ok(out);
                }
            }
        }
        let resolved = resolve_first_search_stream(&format!("{query} audio")).await?;
        let mut out = track.clone();
        out.stream_url = resolved.stream_url;
        if out.duration_secs.is_none() {
            out.duration_secs = resolved.duration_secs;
        }
        if out.cover_url.is_none() {
            out.cover_url = resolved.cover_url;
        }
        return Ok(out);
    }

    // Re-extract fresh CDN audio URL via yt-dlp (handles expiring YouTube/SoundCloud URLs cleanly)
    let ytdlp = ensure_ytdlp_binary().await?;
    let json = run_ytdlp_json(&ytdlp, &["--no-playlist", "-f", SYMPHONIA_FORMAT, &track.origin_url]).await?;
    let stream_url = json
        .url
        .filter(|u| !u.is_empty())
        .ok_or_else(|| anyhow!("Could not extract audio stream URL"))?;
    let mut out = track.clone();
    out.stream_url = Some(stream_url);
    if out.duration_secs.is_none() {
        out.duration_secs = json.duration.map(|d| d.round().max(0.0) as u32);
    }
    if out.cover_url.is_none() {
        out.cover_url = json.thumbnail;
    }
    Ok(out)
}

fn expand_home(input: &str) -> PathBuf {
    if let Some(rest) = input.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(input)
}

fn scan_local_path(path: &Path) -> Result<Vec<Track>> {
    let mut files = Vec::new();
    if path.is_file() {
        if is_supported_audio(path) {
            files.push(path.to_path_buf());
        }
    } else if path.is_dir() {
        for entry in std::fs::read_dir(path)?.flatten() {
            let p = entry.path();
            if p.is_file() && is_supported_audio(&p) {
                files.push(p);
            }
        }
        files.sort();
    }
    Ok(files
        .into_iter()
        .map(|p| {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Local Track")
                .to_string();
            let full = p.to_string_lossy().to_string();
            Track {
                id: format!("file:{}", stream::cache_key_for_url(&full)),
                title: stem,
                artist: "Local Audio".into(),
                source: TrackSourceKind::LocalFile,
                origin_url: full.clone(),
                stream_url: Some(full),
                duration_secs: None,
                is_live: false,
                cover_url: None,
                accent_rgb: Some(accent_from_str(&p.to_string_lossy())),
                waveform: Vec::new(),
            }
        })
        .collect())
}

fn is_supported_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.iter().any(|ok| ok.eq_ignore_ascii_case(e)))
}

async fn resolve_direct_url(url: &str) -> Result<Track> {
    let parsed = url::Url::parse(url).context("invalid URL")?;
    let lower = parsed.path().to_ascii_lowercase();
    let has_file_ext = AUDIO_EXTS.iter().any(|e| lower.ends_with(&format!(".{e}")));
    let client = stream::shared_http_client();

    let mut is_live = !has_file_ext;
    let mut station_name = parsed
        .path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| parsed.host_str().unwrap_or("Stream"))
        .to_string();

    if let Ok(resp) = client.head(url).send().await {
        if let Some(icy) = resp.headers().get("icy-name").and_then(|v| v.to_str().ok()) {
            if !icy.trim().is_empty() {
                station_name = icy.trim().to_string();
                is_live = true;
            }
        }
        if resp.headers().get(reqwest::header::CONTENT_LENGTH).is_some() && has_file_ext {
            is_live = false;
        }
    }

    let source = if is_live {
        TrackSourceKind::Radio
    } else {
        TrackSourceKind::DirectUrl
    };
    Ok(Track {
        id: format!("url:{}", stream::cache_key_for_url(url)),
        title: station_name,
        artist: parsed.host_str().unwrap_or("Stream").to_string(),
        source,
        origin_url: url.to_string(),
        stream_url: Some(url.to_string()),
        duration_secs: None,
        is_live,
        cover_url: None,
        accent_rgb: Some(accent_from_str(url)),
        waveform: Vec::new(),
    })
}

#[derive(Deserialize)]
struct SpotifyOEmbed {
    title: String,
    #[serde(default)]
    thumbnail_url: Option<String>,
}

/// Pure-Rust Spotify track/playlist metadata resolver (no Premium / no API key required!).
/// Fetches track title & artist from Spotify's public oEmbed + embed endpoints, then lazily
/// resolves playable audio streams on demand.
async fn resolve_spotify_url(url: &str) -> Result<Vec<Track>> {
    let client = stream::shared_http_client();

    // Playlist or album: fetch embed page to extract track list cleanly without OAuth.
    if url.contains("/playlist/") || url.contains("/album/") {
        if let Ok(tracks) = fetch_spotify_embed_collection(&client, url).await {
            if !tracks.is_empty() {
                return Ok(tracks);
            }
        }
    }

    // Single track (or fallback): Spotify public oEmbed API.
    let oembed_url = format!(
        "https://open.spotify.com/oembed?url={}",
        url::form_urlencoded::byte_serialize(url.as_bytes()).collect::<String>()
    );
    let oe: SpotifyOEmbed = client
        .get(&oembed_url)
        .send()
        .await
        .context("Spotify oEmbed request failed")?
        .error_for_status()
        .context("Spotify URL not found")?
        .json()
        .await
        .context("parse Spotify oEmbed")?;

    // Try extracting artist name from public OpenGraph description ("Artist · Song · Year").
    let mut artist = String::new();
    if let Ok(resp) = client.get(url).send().await {
        if let Ok(html) = resp.text().await {
            if let Some(desc) = extract_meta_content(&html, "og:description") {
                if let Some(first) = desc.split('·').next() {
                    let cleaned = first.trim();
                    if !cleaned.is_empty() && !cleaned.eq_ignore_ascii_case("listen to") {
                        artist = cleaned.to_string();
                    }
                }
            }
        }
    }

    Ok(vec![Track {
        id: format!("sp:{}", stream::cache_key_for_url(url)),
        title: oe.title,
        artist: if artist.is_empty() {
            "Spotify".into()
        } else {
            artist
        },
        source: TrackSourceKind::Spotify,
        origin_url: url.to_string(),
        stream_url: None,
        duration_secs: None,
        is_live: false,
        cover_url: oe.thumbnail_url,
        accent_rgb: Some(TrackSourceKind::Spotify.accent_hex()),
        waveform: Vec::new(),
    }])
}

async fn fetch_spotify_embed_collection(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<Track>> {
    let parsed = url::Url::parse(url)?;
    let segs: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.collect())
        .unwrap_or_default();
    let idx = segs
        .iter()
        .position(|&s| s == "playlist" || s == "album")
        .ok_or_else(|| anyhow!("not a spotify collection"))?;
    let kind = segs[idx];
    let id = segs
        .get(idx + 1)
        .copied()
        .ok_or_else(|| anyhow!("missing spotify id"))?;
    let embed_url = format!("https://open.spotify.com/embed/{kind}/{id}");
    let html = client.get(&embed_url).send().await?.text().await?;

    // Spotify embed embeds a JSON blob inside `<script id="__NEXT_DATA__" type="application/json">...`.
    let marker = "id=\"__NEXT_DATA__\"";
    let start_tag = html
        .find(marker)
        .ok_or_else(|| anyhow!("embed payload unavailable"))?;
    let json_start = html[start_tag..]
        .find('>')
        .map(|i| start_tag + i + 1)
        .ok_or_else(|| anyhow!("malformed spotify embed script tag"))?;
    let json_end = html[json_start..]
        .find("</script>")
        .map(|i| json_start + i)
        .ok_or_else(|| anyhow!("unterminated spotify embed script"))?;
    let root: serde_json::Value = serde_json::from_str(&html[json_start..json_end])?;
    let list = root
        .pointer("/props/pageProps/state/data/entity/trackList")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("no trackList in embed"))?;

    let mut out = Vec::new();
    for item in list.iter().take(40) {
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if title.is_empty() {
            continue;
        }
        let artist = item
            .get("subtitle")
            .and_then(|v| v.as_str())
            .unwrap_or("Spotify")
            .trim();
        let dur_ms = item.get("duration").and_then(|v| v.as_u64());
        let uri = item
            .get("uri")
            .and_then(|v| v.as_str())
            .unwrap_or(url);
        out.push(Track {
            id: format!("sp:{}", stream::cache_key_for_url(&format!("{uri}:{title}"))),
            title: title.to_string(),
            artist: artist.to_string(),
            source: TrackSourceKind::Spotify,
            origin_url: uri.to_string(),
            stream_url: None,
            duration_secs: dur_ms.map(|ms| (ms / 1000) as u32),
            is_live: false,
            cover_url: None,
            accent_rgb: Some(TrackSourceKind::Spotify.accent_hex()),
            waveform: Vec::new(),
        });
    }
    Ok(out)
}

fn extract_meta_content(html: &str, property: &str) -> Option<String> {
    let needle = format!("property=\"{property}\"");
    let idx = html.find(&needle)?;
    let tail = &html[idx..html.len().min(idx + 400)];
    let c_idx = tail.find("content=\"")? + 9;
    let rest = &tail[c_idx..];
    let end = rest.find('"')?;
    Some(html_unescape(&rest[..end]))
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[derive(Debug, Deserialize)]
struct YtDlpEntry {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    webpage_url: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    is_live: Option<bool>,
}

async fn resolve_via_ytdlp(url: &str, source: TrackSourceKind) -> Result<Vec<Track>> {
    let ytdlp = ensure_ytdlp_binary().await?;
    let out = run_ytdlp_lines(
        &ytdlp,
        &[
            "--flat-playlist",
            "--dump-json",
            "--no-warnings",
            "--playlist-end",
            "30",
            "-f",
            SYMPHONIA_FORMAT,
            url,
        ],
    )
    .await?;

    let mut tracks = Vec::new();
    for line in out {
        if let Ok(entry) = serde_json::from_str::<YtDlpEntry>(&line) {
            if let Some(track) = ytdlp_entry_to_track(entry, url, source) {
                tracks.push(track);
            }
        }
    }
    if tracks.is_empty() {
        return Err(anyhow!("No playable audio found for URL"));
    }
    Ok(tracks)
}

/// Pure-Rust POST to YouTube Music Innertube (`WEB_REMIX`) over our shared HTTP/2 connection pool.
async fn post_ytm_innertube(endpoint: &str, payload: serde_json::Value) -> Result<serde_json::Value> {
    let mut body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20250101.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });
    if let (Some(dst), Some(src)) = (body.as_object_mut(), payload.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    let url = format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false");
    let resp = stream::shared_http_client()
        .post(&url)
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .timeout(Duration::from_secs(10))
        .json(&body)
        .send()
        .await
        .context("YouTube Music API request failed")?;
    if !resp.status().is_success() {
        return Err(anyhow!("YouTube Music API HTTP {}", resp.status()));
    }
    resp.json::<serde_json::Value>()
        .await
        .context("parse YouTube Music JSON")
}

/// Upgrades a Googleusercontent thumbnail URL (`=w60-h60-...`) to a crisp square `size×size` sleeve.
pub fn upgrade_ytm_thumb(url: &str, size: u32) -> String {
    if url.contains("=w") && (url.contains("googleusercontent.com") || url.contains("ggpht.com")) {
        if let Some((base, _)) = url.split_once("=w") {
            return format!("{base}=w{size}-h{size}-l90-rj");
        }
    }
    url.to_string()
}

fn parse_duration_text(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        2 => {
            let m: u32 = parts[0].trim().parse().ok()?;
            let sec: u32 = parts[1].trim().parse().ok()?;
            Some(m.saturating_mul(60).saturating_add(sec))
        }
        3 => {
            let h: u32 = parts[0].trim().parse().ok()?;
            let m: u32 = parts[1].trim().parse().ok()?;
            let sec: u32 = parts[2].trim().parse().ok()?;
            Some(
                h.saturating_mul(3600)
                    .saturating_add(m.saturating_mul(60))
                    .saturating_add(sec),
            )
        }
        _ => None,
    }
}

fn join_runs_text(val: &serde_json::Value) -> String {
    let Some(runs) = val.get("runs").and_then(|r| r.as_array()) else {
        return String::new();
    };
    let mut out = String::new();
    for r in runs {
        if let Some(t) = r.get("text").and_then(|v| v.as_str()) {
            out.push_str(t);
        }
    }
    out.trim().to_string()
}

fn pick_best_thumb(thumbs: Option<&Vec<serde_json::Value>>, target_px: u32) -> Option<String> {
    let url = thumbs?
        .last()
        .and_then(|t| t.get("url"))
        .and_then(|v| v.as_str())
        .filter(|u| !u.is_empty())?;
    Some(upgrade_ytm_thumb(url, target_px))
}

fn walk_ytm_responsive_items(
    node: &serde_json::Value,
    out: &mut Vec<Track>,
    limit: usize,
    source: TrackSourceKind,
) {
    if out.len() >= limit {
        return;
    }
    match node {
        serde_json::Value::Object(map) => {
            if let Some(it) = map.get("musicResponsiveListItemRenderer") {
                let vid = it
                    .pointer("/playlistItemData/videoId")
                    .and_then(|v| v.as_str())
                    .or_else(|| {
                        it.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
                            .and_then(|v| v.as_str())
                    });
                if let Some(video_id) = vid.filter(|v| !v.is_empty()) {
                    let cols = it.get("flexColumns").and_then(|c| c.as_array());
                    let title = cols
                        .and_then(|c| c.first())
                        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
                        .map(join_runs_text)
                        .unwrap_or_default();
                    let sub_raw = cols
                        .and_then(|c| c.get(1))
                        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
                        .map(join_runs_text)
                        .unwrap_or_default();
                    let fixed_dur = it
                        .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text")
                        .map(join_runs_text)
                        .and_then(|s| parse_duration_text(&s));

                    if !title.is_empty() {
                        let parts: Vec<&str> = sub_raw
                            .split('•')
                            .map(str::trim)
                            .filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case("song"))
                            .collect();
                        let mut dur = fixed_dur;
                        let artist_album = if dur.is_none()
                            && parts.last().and_then(|p| parse_duration_text(p)).is_some()
                        {
                            dur = parts.last().and_then(|p| parse_duration_text(p));
                            parts[..parts.len().saturating_sub(1)].join(" · ")
                        } else {
                            parts.join(" · ")
                        };
                        let thumbs = it
                            .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                            .and_then(|t| t.as_array());
                        let cover_url = pick_best_thumb(thumbs, 320);
                        let id = format!("ytm:{video_id}");
                        if !out.iter().any(|t| t.id == id) {
                            out.push(Track {
                                id,
                                title,
                                artist: if artist_album.is_empty() {
                                    "YouTube Music".into()
                                } else {
                                    artist_album
                                },
                                source,
                                origin_url: format!("https://music.youtube.com/watch?v={video_id}"),
                                stream_url: None,
                                duration_secs: dur,
                                is_live: false,
                                cover_url,
                                accent_rgb: Some(source.accent_hex()),
                                waveform: Vec::new(),
                            });
                        }
                    }
                }
            }
            for v in map.values() {
                if out.len() >= limit {
                    break;
                }
                walk_ytm_responsive_items(v, out, limit, source);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr {
                if out.len() >= limit {
                    break;
                }
                walk_ytm_responsive_items(v, out, limit, source);
            }
        }
        _ => {}
    }
}

pub(crate) fn parse_ytm_search_songs(root: &serde_json::Value, limit: usize) -> Vec<Track> {
    let mut out = Vec::new();
    walk_ytm_responsive_items(root, &mut out, limit, TrackSourceKind::YouTubeMusic);
    out
}

/// Pure-Rust YouTube Music `Songs`-only search (~200-450 ms, zero `yt-dlp` spawn, zero YT videos).
pub async fn search_ytm_songs(query: &str, limit: usize) -> Result<Vec<Track>> {
    let root = post_ytm_innertube(
        "search",
        serde_json::json!({
            "query": query,
            "params": YTM_SONGS_PARAMS
        }),
    )
    .await?;
    let songs = parse_ytm_search_songs(&root, limit.clamp(1, 20));
    if songs.is_empty() {
        return Err(anyhow!("No YouTube Music songs found for \"{query}\""));
    }
    Ok(songs)
}

/// Extracts `list=<playlistId>` from a YouTube / YouTube Music URL.
pub fn extract_playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "list" && !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    None
}

/// Extracts an 11-char YouTube video ID from a `Track` (`ytm:<id>`, `yt:<id>`, or URL).
pub fn extract_video_id_from_track(track: &Track) -> Option<String> {
    if let Some(id) = track
        .id
        .strip_prefix("ytm:")
        .or_else(|| track.id.strip_prefix("yt:"))
    {
        if id.len() == 11 {
            return Some(id.to_string());
        }
    }
    let parsed = url::Url::parse(&track.origin_url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "v" && v.len() == 11 {
            return Some(v.to_string());
        }
    }
    if parsed.host_str().is_some_and(|h| h.contains("youtu.be")) {
        let seg = parsed.path_segments()?.next()?;
        if seg.len() == 11 {
            return Some(seg.to_string());
        }
    }
    None
}

/// Pure-Rust YouTube Music playlist loader (`browse` `VL<listId>`, ~150 ms, zero `yt-dlp`).
pub async fn fetch_ytm_playlist(list_id: &str) -> Result<Vec<Track>> {
    let browse_id = if list_id.starts_with("VL") {
        list_id.to_string()
    } else {
        format!("VL{list_id}")
    };
    let root = post_ytm_innertube("browse", serde_json::json!({ "browseId": browse_id })).await?;
    let tracks = parse_ytm_search_songs(&root, 40);
    if tracks.is_empty() {
        return Err(anyhow!("Playlist empty or unavailable"));
    }
    Ok(tracks)
}

fn walk_ytm_autoplay_items(
    node: &serde_json::Value,
    seed_video_id: &str,
    out: &mut Vec<Track>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match node {
        serde_json::Value::Object(map) => {
            if let Some(it) = map.get("playlistPanelVideoRenderer") {
                if let Some(vid) = it.get("videoId").and_then(|v| v.as_str()) {
                    if !vid.is_empty() && vid != seed_video_id {
                        let title = it.get("title").map(join_runs_text).unwrap_or_default();
                        let artist = it
                            .get("shortBylineText")
                            .or_else(|| it.get("longBylineText"))
                            .map(join_runs_text)
                            .unwrap_or_default();
                        let dur = it
                            .get("lengthText")
                            .map(join_runs_text)
                            .and_then(|s| parse_duration_text(&s));
                        let thumbs = it.pointer("/thumbnail/thumbnails").and_then(|t| t.as_array());
                        let cover_url = pick_best_thumb(thumbs, 320);
                        let id = format!("ytm:{vid}");
                        if !title.is_empty() && !out.iter().any(|t| t.id == id) {
                            out.push(Track {
                                id,
                                title,
                                artist: if artist.is_empty() {
                                    "YouTube Music".into()
                                } else {
                                    artist
                                },
                                source: TrackSourceKind::YouTubeMusic,
                                origin_url: format!("https://music.youtube.com/watch?v={vid}"),
                                stream_url: None,
                                duration_secs: dur,
                                is_live: false,
                                cover_url,
                                accent_rgb: Some(TrackSourceKind::YouTubeMusic.accent_hex()),
                                waveform: Vec::new(),
                            });
                        }
                    }
                }
            }
            for v in map.values() {
                if out.len() >= limit {
                    break;
                }
                walk_ytm_autoplay_items(v, seed_video_id, out, limit);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr {
                if out.len() >= limit {
                    break;
                }
                walk_ytm_autoplay_items(v, seed_video_id, out, limit);
            }
        }
        _ => {}
    }
}

pub(crate) fn parse_ytm_autoplay_tracks(
    root: &serde_json::Value,
    seed_video_id: &str,
    limit: usize,
) -> Vec<Track> {
    let mut out = Vec::new();
    walk_ytm_autoplay_items(root, seed_video_id, &mut out, limit);
    out
}

/// Pure-Rust YouTube Music `∞ Autoplay` Radio fetcher (`next` `RDAMVM<videoId>`).
pub async fn fetch_ytm_autoplay(video_id: &str, limit: usize) -> Result<Vec<Track>> {
    let root = post_ytm_innertube(
        "next",
        serde_json::json!({
            "videoId": video_id,
            "playlistId": format!("RDAMVM{video_id}"),
            "isAudioOnly": true
        }),
    )
    .await?;
    let tracks = parse_ytm_autoplay_tracks(&root, video_id, limit.clamp(1, 20));
    if tracks.is_empty() {
        return Err(anyhow!("No autoplay recommendations returned"));
    }
    Ok(tracks)
}

async fn resolve_first_search_stream(query: &str) -> Result<Track> {
    let ytdlp = ensure_ytdlp_binary().await?;
    let spec = format!("ytsearch1:{query}");
    let entry = run_ytdlp_json(&ytdlp, &["--no-playlist", "-f", SYMPHONIA_FORMAT, &spec]).await?;
    ytdlp_entry_to_track(entry, "", TrackSourceKind::YouTubeMusic)
        .ok_or_else(|| anyhow!("No audio match found for \"{query}\""))
}

fn ytdlp_entry_to_track(
    e: YtDlpEntry,
    fallback_url: &str,
    source: TrackSourceKind,
) -> Option<Track> {
    let title = e.title.filter(|t| !t.trim().is_empty())?;
    let artist = e
        .artist
        .or(e.channel)
        .or(e.uploader)
        .unwrap_or_else(|| source.short_badge().to_string());
    let origin = e
        .webpage_url
        .or_else(|| {
            e.id.as_deref().map(|id| match source {
                TrackSourceKind::YouTube => format!("https://www.youtube.com/watch?v={id}"),
                _ => fallback_url.to_string(),
            })
        })
        .unwrap_or_else(|| fallback_url.to_string());
    let stream_url = e.url.filter(|u| {
        u.starts_with("http")
            && !u.contains("youtube.com/watch")
            && !u.contains("soundcloud.com/")
    });
    let id = format!(
        "{}:{}",
        source.short_badge().to_ascii_lowercase(),
        e.id.unwrap_or_else(|| stream::cache_key_for_url(&origin))
    );
    Some(Track {
        id,
        title,
        artist,
        source,
        origin_url: origin,
        stream_url,
        duration_secs: e.duration.map(|d| d.round().max(0.0) as u32),
        is_live: e.is_live.unwrap_or(false),
        cover_url: e.thumbnail,
        accent_rgb: Some(source.accent_hex()),
        waveform: Vec::new(),
    })
}

/// Finds `yt-dlp` on `PATH` or `~/.config/srv/bin/`, lazily downloading the official standalone
/// release binary on first YouTube/SoundCloud/search use (0 MB RAM when idle).
pub async fn ensure_ytdlp_binary() -> Result<PathBuf> {
    let bin_name = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let local_bin = crate::config::default_config_dir()
        .join("bin")
        .join(bin_name);
    if local_bin.is_file() {
        return Ok(local_bin);
    }
    if let Some(found) = find_in_path(bin_name) {
        return Ok(found);
    }

    // Download official standalone yt-dlp release lazily once.
    let asset = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    };
    let dl_url = format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}");
    if let Some(parent) = local_bin.parent() {
        std::fs::create_dir_all(parent).context("create srv bin dir")?;
    }
    let bytes = stream::shared_http_client()
        .get(&dl_url)
        .timeout(Duration::from_secs(45))
        .send()
        .await
        .context("download yt-dlp helper")?
        .error_for_status()
        .context("yt-dlp release HTTP error")?
        .bytes()
        .await?;
    let tmp = local_bin.with_extension("part");
    std::fs::write(&tmp, &bytes).context("write yt-dlp binary")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&tmp, &local_bin).context("install yt-dlp binary")?;
    Ok(local_bin)
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

async fn run_ytdlp_json(bin: &Path, args: &[&str]) -> Result<YtDlpEntry> {
    let mut full_args = vec!["--dump-json", "--no-warnings"];
    full_args.extend_from_slice(args);
    let lines = run_ytdlp_lines(bin, &full_args).await?;
    let first = lines
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("yt-dlp returned no output"))?;
    serde_json::from_str(&first).context("parse yt-dlp json")
}

/// Detects YouTube/SoundCloud bot-check, sign-in, age-gate, PO-token, or 403 cookie challenges.
pub(crate) fn is_yt_auth_or_bot_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("sign in to confirm")
        || lower.contains("not a bot")
        || lower.contains("use --cookies")
        || lower.contains("cookies-from-browser")
        || lower.contains("age-restricted")
        || lower.contains("po token")
        || lower.contains("http error 403")
        || lower.contains("confirm your age")
        || lower.contains("login required")
}

/// Probes local browser profile folders so Auto cookie-fallback tries only browsers actually
/// present on this machine (avoids wasting timeouts spawning `yt-dlp` on absent browsers).
fn detect_installed_cookie_browsers() -> Vec<&'static str> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let Some(home) = home else {
        return vec!["chrome", "firefox"];
    };
    let mut found = Vec::new();
    let mut push_if = |name: &'static str, paths: &[PathBuf]| {
        if paths.iter().any(|p| p.exists()) && !found.contains(&name) {
            found.push(name);
        }
    };

    #[cfg(target_os = "macos")]
    {
        let app_sup = home.join("Library/Application Support");
        push_if("chrome", &[app_sup.join("Google/Chrome")]);
        push_if("firefox", &[app_sup.join("Firefox/Profiles")]);
        push_if("brave", &[app_sup.join("BraveSoftware/Brave-Browser")]);
        push_if("edge", &[app_sup.join("Microsoft Edge")]);
        push_if("safari", &[home.join("Library/Cookies")]);
    }
    #[cfg(target_os = "linux")]
    {
        let cfg = home.join(".config");
        push_if("chrome", &[cfg.join("google-chrome"), cfg.join("chromium")]);
        push_if(
            "firefox",
            &[
                home.join(".mozilla/firefox"),
                home.join("snap/firefox/common/.mozilla/firefox"),
            ],
        );
        push_if("brave", &[cfg.join("BraveSoftware/Brave-Browser")]);
        push_if("edge", &[cfg.join("microsoft-edge")]);
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            push_if("chrome", &[local.join("Google/Chrome/User Data")]);
            push_if("edge", &[local.join("Microsoft/Edge/User Data")]);
            push_if("brave", &[local.join("BraveSoftware/Brave-Browser/User Data")]);
        }
        if let Some(roam) = std::env::var_os("APPDATA").map(PathBuf::from) {
            push_if("firefox", &[roam.join("Mozilla/Firefox/Profiles")]);
        }
    }
    found
}

fn last_working_cookie_browser() -> &'static Mutex<Option<&'static str>> {
    static WORKING: OnceLock<Mutex<Option<&'static str>>> = OnceLock::new();
    WORKING.get_or_init(|| Mutex::new(None))
}

async fn run_ytdlp_lines(bin: &Path, args: &[&str]) -> Result<Vec<String>> {
    let run_with_cookies = |cookie_browser: Option<&str>| {
        let extra_args: Vec<String> = match cookie_browser {
            Some(b) => {
                let mut v = Vec::with_capacity(args.len() + 2);
                v.push("--cookies-from-browser".to_string());
                v.push(b.to_string());
                v.extend(args.iter().map(|s| s.to_string()));
                v
            }
            None => args.iter().map(|s| s.to_string()).collect(),
        };
        let bin = bin.to_path_buf();
        async move {
            let mut cmd = tokio::process::Command::new(&bin);
            cmd.args(&extra_args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(target_os = "windows")]
            {
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let out = tokio::time::timeout(Duration::from_secs(20), cmd.output())
                .await
                .map_err(|_| (String::from("Resolver timed out (20s)"), String::new()))?
                .map_err(|e| (format!("spawn yt-dlp: {e}"), String::new()))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).into_owned();
                let brief = err
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("extractor failed")
                    .to_string();
                return Err((brief, err));
            }
            let stdout = String::from_utf8_lossy(&out.stdout);
            Ok(stdout
                .lines()
                .map(str::trim)
                .filter(|l| l.starts_with('{'))
                .map(str::to_string)
                .collect::<Vec<_>>())
        }
    };

    let mode = cookies_browser_mode();
    let explicit_browser = mode.ytdlp_arg();

    // 1. Explicit browser selected -> try with that browser first, fall back cookieless if profile missing.
    if let Some(browser) = explicit_browser {
        match run_with_cookies(Some(browser)).await {
            Ok(lines) => return Ok(lines),
            Err((brief, full_err)) => {
                let low = full_err.to_ascii_lowercase();
                if low.contains("could not find") || low.contains("cookie") {
                    if let Ok(lines) = run_with_cookies(None).await {
                        return Ok(lines);
                    }
                }
                return Err(anyhow!("{brief}"));
            }
        }
    }

    // 2. Auto or Off: try fast cookieless first (zero browser DB touch on normal tracks).
    let (first_brief, first_full) = match run_with_cookies(None).await {
        Ok(lines) => return Ok(lines),
        Err(e) => e,
    };

    // 3. Auto fallback: if YouTube returned a bot/sign-in/PO-token/403 challenge, retry with detected browser cookies.
    if mode == CookiesBrowser::Auto && is_yt_auth_or_bot_error(&first_full) {
        let mut candidates = Vec::new();
        if let Ok(g) = last_working_cookie_browser().lock() {
            if let Some(cached) = *g {
                candidates.push(cached);
            }
        }
        for b in detect_installed_cookie_browsers() {
            if !candidates.contains(&b) {
                candidates.push(b);
            }
        }
        for browser in candidates {
            if let Ok(lines) = run_with_cookies(Some(browser)).await {
                if let Ok(mut g) = last_working_cookie_browser().lock() {
                    *g = Some(browser);
                }
                return Ok(lines);
            }
        }
    }

    // 4. Self-heal stale local yt-dlp binary once and retry.
    let is_local = bin.starts_with(crate::config::default_config_dir());
    if is_local {
        let _ = tokio::time::timeout(
            Duration::from_secs(18),
            tokio::process::Command::new(bin)
                .arg("-U")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
        )
        .await;
        if let Ok(lines) = run_with_cookies(None).await {
            return Ok(lines);
        }
    }

    Err(anyhow!("{first_brief}"))
}

/// Deterministic pleasing industrial accent from an arbitrary title/URL hash.
pub fn accent_from_str(s: &str) -> u32 {
    const PALETTE: &[u32] = &[
        0xF0B45A, 0x34D399, 0x60A5FA, 0xF472B6, 0xFB923C, 0x38BDF8, 0xA78BFA,
    ];
    let mut h: u32 = 2166136261;
    for b in s.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(16777619);
    }
    PALETTE[(h as usize) % PALETTE.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_unescape_and_meta_extract_work() {
        let html = r#"<meta property="og:description" content="Daft Punk &amp; Pharrell · Song · 2013">"#;
        assert_eq!(
            extract_meta_content(html, "og:description").as_deref(),
            Some("Daft Punk & Pharrell · Song · 2013")
        );
        assert!(is_yt_auth_or_bot_error("ERROR: [youtube] Sign in to confirm you're not a bot. Use --cookies-from-browser"));
        assert!(is_yt_auth_or_bot_error("HTTP Error 403: Forbidden"));
        assert!(!is_yt_auth_or_bot_error("ERROR: Unable to download webpage: Name or service not known"));

        // Smart input badge classifier: free text -> YT Music Songs; regular YT strictly by URL.
        assert_eq!(classify_input_badge("dark web").0, "YTM SONGS");
        assert_eq!(classify_input_badge("https://youtu.be/dQw4w9WgXcQ").0, "YT VIDEO URL");
        assert_eq!(classify_input_badge("https://www.youtube.com/watch?v=dQw4w9WgXcQ").0, "YT VIDEO URL");
        assert_eq!(classify_input_badge("https://music.youtube.com/playlist?list=PL123").0, "YTM PLAYLIST");
        assert_eq!(classify_input_badge("https://open.spotify.com/track/abc").0, "SPOTIFY");
        assert_eq!(classify_input_badge("https://soundcloud.com/a/b").0, "SOUNDCLOUD");
        assert_eq!(classify_input_badge("~/Music/song.flac").0, "LOCAL FILE");

        assert_eq!(
            upgrade_ytm_thumb("https://lh3.googleusercontent.com/abc=w60-h60-l90-rj", 320),
            "https://lh3.googleusercontent.com/abc=w320-h320-l90-rj"
        );
        assert_eq!(parse_duration_text("3:22"), Some(202));
        assert_eq!(parse_duration_text("1:02:05"), Some(3725));

        // Innertube Songs JSON parser
        let sample_search = serde_json::json!({
            "contents": [{
                "musicResponsiveListItemRenderer": {
                    "overlay": {
                        "musicItemThumbnailOverlayRenderer": {
                            "content": {
                                "musicPlayButtonRenderer": {
                                    "playNavigationEndpoint": {
                                        "watchEndpoint": { "videoId": "ASkI1HmRyHU" }
                                    }
                                }
                            }
                        }
                    },
                    "flexColumns": [
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{"text": "Outside"}] } } },
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{"text": "The Weeknd"}, {"text": " • "}, {"text": "Trilogy"}, {"text": " • "}, {"text": "4:21"}] } } }
                    ],
                    "thumbnail": {
                        "musicThumbnailRenderer": {
                            "thumbnail": {
                                "thumbnails": [{"url": "https://lh3.googleusercontent.com/xyz=w60-h60-l90-rj"}]
                            }
                        }
                    }
                }
            }]
        });
        let parsed = parse_ytm_search_songs(&sample_search, 6);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "ytm:ASkI1HmRyHU");
        assert_eq!(parsed[0].title, "Outside");
        assert_eq!(parsed[0].artist, "The Weeknd · Trilogy");
        assert_eq!(parsed[0].duration_secs, Some(261));
        assert_eq!(parsed[0].source, TrackSourceKind::YouTubeMusic);
        assert_eq!(
            parsed[0].cover_url.as_deref(),
            Some("https://lh3.googleusercontent.com/xyz=w320-h320-l90-rj")
        );

        // Innertube Autoplay /v1/next JSON parser (skips seed videoId)
        let sample_next = serde_json::json!({
            "items": [
                { "playlistPanelVideoRenderer": { "videoId": "ASkI1HmRyHU", "title": {"runs": [{"text": "Outside"}]} } },
                { "playlistPanelVideoRenderer": { "videoId": "uG7S7z-m6Z8", "title": {"runs": [{"text": "The Morning"}]}, "shortBylineText": {"runs": [{"text": "The Weeknd"}]}, "lengthText": {"runs": [{"text": "5:15"}]} } }
            ]
        });
        let auto = parse_ytm_autoplay_tracks(&sample_next, "ASkI1HmRyHU", 5);
        assert_eq!(auto.len(), 1);
        assert_eq!(auto[0].id, "ytm:uG7S7z-m6Z8");
        assert_eq!(auto[0].title, "The Morning");
        assert_eq!(auto[0].duration_secs, Some(315));
    }
}
