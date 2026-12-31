use crate::commands::settings::{build_common_args, build_youtube_args, DownloadSettingsState};
use crate::commands::instagram::{self, MediaItem};
use crate::sidecar;
use crate::soundcloud;
use crate::twitter;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatEntry {
    pub itag: Option<String>,
    #[serde(rename = "formatId")]
    pub format_id: Option<String>,
    #[serde(rename = "qualityLabel")]
    pub quality_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoInfo {
    pub title: String,
    pub author: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
    pub source: String,
    pub formats: Vec<FormatEntry>,
    /// Photos and videos of the post (Instagram only)
    pub items: Vec<MediaItem>,
    /// Song details published by the source itself (SoundCloud only)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song: Option<SongInfo>,
    /// false = silent source (GIFs on X), the frontend hides the audio option
    #[serde(rename = "hasAudio")]
    pub has_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SongInfo {
    /// Set by the artist or label. Often missing, unlike the uploader.
    pub artist: Option<String>,
    pub year: Option<String>,
    pub cover_url: Option<String>,
    pub cover_url_fallback: Option<String>,
}

const INFO_TTL: Duration = Duration::from_secs(10 * 60);

/// TikTok / Twitch / X / SoundCloud metadata of the last few minutes, so reopening a link does
/// not run yt-dlp again. In memory only: thumbnail URLs expire.
#[derive(Default)]
pub struct InfoCache(Mutex<HashMap<String, (Instant, VideoInfo)>>);

impl InfoCache {
    fn get(&self, url: &str, now: Instant) -> Option<VideoInfo> {
        let mut entries = self.0.lock().ok()?;
        entries.retain(|_, (stored_at, _)| now.duration_since(*stored_at) < INFO_TTL);
        entries.get(url).map(|(_, info)| info.clone())
    }

    fn insert(&self, url: &str, info: &VideoInfo, now: Instant) {
        if let Ok(mut entries) = self.0.lock() {
            entries.insert(url.to_string(), (now, info.clone()));
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct YtDlpFormat {
    pub(crate) format_id: Option<String>,
    pub(crate) width: Option<f64>,
    pub(crate) height: Option<f64>,
    #[serde(default)]
    pub(crate) fps: Option<f64>,
    pub(crate) tbr: Option<f64>,
    pub(crate) vcodec: Option<String>,
    pub(crate) acodec: Option<String>,
    pub(crate) format_note: Option<String>,
    pub(crate) url: Option<String>,
}

#[derive(Deserialize)]
struct YtDlpThumbnail {
    id: Option<String>,
    url: String,
}

#[derive(Deserialize)]
struct YtDlpInfo {
    #[serde(rename = "_type")]
    kind: Option<String>,
    artists: Option<Vec<String>>,
    release_date: Option<String>,
    upload_date: Option<String>,
    thumbnails: Option<Vec<YtDlpThumbnail>>,
    title: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
    formats: Option<Vec<YtDlpFormat>>,
    playlist_index: Option<u32>,
}

fn detect_source(url: &str) -> &'static str {
    if url.contains("youtube.com") || url.contains("youtu.be") {
        "youtube"
    } else if url.contains("tiktok.com") {
        "tiktok"
    } else if url.contains("twitch.tv") || url.contains("clips.twitch.tv") {
        "twitch"
    } else if url.contains("instagram.com") {
        "instagram"
    } else if twitter::is_twitter_url(url) {
        "twitter"
    } else if soundcloud::is_soundcloud_url(url) {
        "soundcloud"
    } else {
        "unknown"
    }
}

fn collect_formats_by_filter<F>(formats: &[YtDlpFormat], predicate: F) -> Vec<FormatEntry>
where
    F: Fn(&YtDlpFormat) -> bool,
{
    let mut seen = std::collections::HashSet::new();
    let mut result: Vec<FormatEntry> = formats
        .iter()
        .filter(|f| predicate(f) && f.height.map(|h| h >= 144.0).unwrap_or(false))
        .filter_map(|f| {
            let h = f.height? as u32;
            if seen.insert(h) {
                Some(FormatEntry {
                    itag: f.format_id.clone(),
                    format_id: None,
                    quality_label: Some(format!("{}p", h)),
                })
            } else {
                None
            }
        })
        .collect();
    result.sort_by(|a, b| {
        let ha: u32 = a.quality_label.as_deref().unwrap_or("0").trim_end_matches('p').parse().unwrap_or(0);
        let hb: u32 = b.quality_label.as_deref().unwrap_or("0").trim_end_matches('p').parse().unwrap_or(0);
        hb.cmp(&ha)
    });
    result
}

fn parse_youtube_formats(formats: &[YtDlpFormat]) -> Vec<FormatEntry> {
    let dash = collect_formats_by_filter(formats, |f| {
        f.vcodec.as_deref().map(|v| v.starts_with("avc")).unwrap_or(false)
            && f.acodec.as_deref() == Some("none")
    });
    if !dash.is_empty() {
        log::debug!("parse_youtube_formats: DASH path ({} formats)", dash.len());
        return dash;
    }
    log::debug!("parse_youtube_formats: DASH unavailable, using muxed fallback");
    collect_formats_by_filter(formats, |f| f.vcodec.as_deref() != Some("none"))
}

fn parse_twitch_formats(formats: &[YtDlpFormat]) -> Vec<FormatEntry> {
    let is_portrait = |f: &YtDlpFormat| {
        f.format_id.as_deref().is_some_and(|id| id.starts_with("portrait"))
    };
    let mut sorted: Vec<&YtDlpFormat> = formats
        .iter()
        .filter(|f| f.vcodec.as_deref() != Some("none"))
        .collect();
    // yt-dlp lists the worst format first and the UI selects the first entry: best
    // landscape format first, portrait versions last.
    sorted.sort_by(|a, b| {
        is_portrait(a)
            .cmp(&is_portrait(b))
            .then(b.height.unwrap_or(0.0).total_cmp(&a.height.unwrap_or(0.0)))
            .then(b.fps.unwrap_or(0.0).total_cmp(&a.fps.unwrap_or(0.0)))
    });
    sorted
        .into_iter()
        .map(|f| FormatEntry {
            itag: None,
            format_id: f.format_id.clone(),
            quality_label: f.format_note.clone().or_else(|| {
                f.height.map(|h| {
                    let fps = f.fps.unwrap_or(0.0).round();
                    let fps = if fps > 30.0 { format!(" {fps}fps") } else { String::new() };
                    let orientation = if is_portrait(f) { " (portrait)" } else { "" };
                    format!("{h}p{fps}{orientation}")
                })
            }),
        })
        .collect()
}

/// Checks that the result is one downloadable track, and extracts its song details.
fn parse_soundcloud(info: &YtDlpInfo) -> Result<SongInfo, String> {
    // A short link can lead to a playlist or a profile
    if info.kind.as_deref() == Some("playlist") {
        return Err(soundcloud::ERR_NOT_TRACK.to_string());
    }
    let has_full_audio = info.formats.as_deref().unwrap_or_default().iter().any(|f| {
        f.format_id.as_deref().map(|id| !id.contains("preview")).unwrap_or(false)
    });
    if !has_full_audio {
        return Err(soundcloud::ERR_PROTECTED.to_string());
    }
    let cover = |id: &str| {
        info.thumbnails.as_deref().unwrap_or_default().iter()
            .find(|t| t.id.as_deref() == Some(id))
            .map(|t| t.url.clone())
    };
    Ok(SongInfo {
        artist: info.artists.as_ref().and_then(|a| a.first().cloned()),
        year: info.release_date.as_ref().or(info.upload_date.as_ref())
            .and_then(|d| d.get(..4).map(String::from)),
        cover_url: cover("original").or_else(|| info.thumbnail.clone()),
        cover_url_fallback: cover("t500x500"),
    })
}

#[tauri::command]
pub async fn fetch_video_info(
    app: AppHandle,
    dl_settings: State<'_, DownloadSettingsState>,
    cache: State<'_, InfoCache>,
    url: String,
) -> Result<VideoInfo, String> {
    let source = detect_source(&url);
    let is_soundcloud = source == "soundcloud";
    let url = if source == "twitter" {
        twitter::canonical_url(&url).ok_or_else(|| "TWITTER_UNSUPPORTED_URL".to_string())?
    } else if is_soundcloud {
        soundcloud::normalize_track_url(&url).ok_or(soundcloud::ERR_NOT_TRACK)?
    } else {
        url
    };
    let cacheable = matches!(source, "tiktok" | "twitch" | "twitter" | "soundcloud");
    if cacheable {
        if let Some(info) = cache.get(&url, Instant::now()) {
            log::info!("fetch_video_info: cache hit url={url}");
            return Ok(info);
        }
    }

    let settings = dl_settings.0.lock().map_err(|e| e.to_string())?.clone();
    if source == "instagram" {
        return instagram::fetch_post(&app, &settings, &url).await;
    }
    let mut args = build_common_args(&settings);
    if source == "twitter" {
        args.extend(twitter::build_args());
    }
    if crate::pot::is_youtube_url(&url) {
        args.extend(build_youtube_args());
        if let Some(token) = crate::pot::get_po_token(&app, &url).await {
            args.extend(crate::pot::build_pot_args(&token));
        }
    }
    if is_soundcloud {
        // Not --dump-json: a playlist behind a short link would print one object per track
        args.extend(["--dump-single-json".to_string(), "--flat-playlist".to_string()]);
    } else {
        args.push("--dump-json".to_string());
    }
    args.extend(["--no-playlist".to_string(), url.clone()]);
    let args_ref: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let output = sidecar::run_sidecar(&app, "yt-dlp", &args_ref, None).await
        .map_err(|e| if is_soundcloud { soundcloud::map_error(e) } else { e })?;

    let info: YtDlpInfo = serde_json::from_str(output.stdout.trim())
        .map_err(|e| {
            log::error!("fetch_video_info: failed to parse yt-dlp output for {url}: {e}");
            format!("failed to parse yt-dlp output: {}", e)
        })?;

    log::info!("fetch_video_info: source={source} url={url}");

    let formats = match source {
        "youtube" => {
            let f = info.formats.as_deref().map(parse_youtube_formats).unwrap_or_default();
            log::info!("fetch_video_info: {} youtube formats resolved", f.len());
            f
        }
        "twitch" => {
            let f = info.formats.as_deref().map(parse_twitch_formats).unwrap_or_default();
            log::info!("fetch_video_info: {} twitch formats resolved", f.len());
            f
        }
        "twitter" => {
            let f = info.formats.as_deref().map(twitter::parse_formats).unwrap_or_default();
            log::info!("fetch_video_info: {} twitter formats resolved", f.len());
            if f.is_empty() {
                return Err("TWITTER_NO_VIDEO".to_string());
            }
            f
        }
        _ => vec![],
    };
    let has_audio =
        source != "twitter" || !info.formats.as_deref().is_some_and(twitter::is_gif);

    let song = if is_soundcloud { Some(parse_soundcloud(&info)?) } else { None };
    // The original artwork can weigh several MB: show the 500x500 one
    let thumbnail = song.as_ref().and_then(|s| s.cover_url_fallback.clone()).or(info.thumbnail);

    let mut title = info.title.unwrap_or_else(|| "Unknown".to_string());
    if source == "twitter" && (info.playlist_index.is_some() || url.contains("/video/")) {
        title = twitter::strip_video_number(&title).to_string();
    }

    let video = VideoInfo {
        title,
        author: info
            .channel
            .or(info.uploader)
            .unwrap_or_else(|| "Unknown".to_string()),
        thumbnail,
        duration: info.duration.map(f64::round),
        source: source.to_string(),
        formats,
        items: vec![],
        has_audio,
        song,
    };
    if cacheable {
        cache.insert(&url, &video, Instant::now());
    }
    Ok(video)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_source_youtube() {
        assert_eq!(detect_source("https://www.youtube.com/watch?v=abc"), "youtube");
    }

    #[test]
    fn detect_source_tiktok() {
        assert_eq!(detect_source("https://www.tiktok.com/@user/video/123"), "tiktok");
    }

    #[test]
    fn detect_source_twitch() {
        assert_eq!(detect_source("https://clips.twitch.tv/abc"), "twitch");
    }

    #[test]
    fn detect_source_instagram() {
        assert_eq!(detect_source("https://www.instagram.com/reel/abc/"), "instagram");
    }

    #[test]
    fn detect_source_soundcloud() {
        assert_eq!(detect_source("https://soundcloud.com/a/b"), "soundcloud");
        assert_eq!(detect_source("https://on.soundcloud.com/abc"), "soundcloud");
    }

    fn soundcloud_info(json: &str) -> YtDlpInfo {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn parse_soundcloud_reads_song_details() {
        let info = soundcloud_info(r#"{
            "_type": "video", "artists": ["80M"], "upload_date": "20250117", "release_date": "20241231",
            "thumbnail": "https://i1.sndcdn.com/x-original.png",
            "thumbnails": [{"id": "t500x500", "url": "https://i1.sndcdn.com/x-t500x500.jpg"},
                           {"id": "original", "url": "https://i1.sndcdn.com/x-original.png"}],
            "formats": [{"format_id": "http_mp3_preview"}, {"format_id": "hls_aac_160k"}]
        }"#);
        assert_eq!(parse_soundcloud(&info), Ok(SongInfo {
            artist: Some("80M".into()),
            year: Some("2024".into()),
            cover_url: Some("https://i1.sndcdn.com/x-original.png".into()),
            cover_url_fallback: Some("https://i1.sndcdn.com/x-t500x500.jpg".into()),
        }));
    }

    #[test]
    fn parse_soundcloud_refuses_playlists_and_previews() {
        let playlist = soundcloud_info(r#"{"_type": "playlist", "title": "Set"}"#);
        assert_eq!(parse_soundcloud(&playlist), Err(soundcloud::ERR_NOT_TRACK.to_string()));
        let preview = soundcloud_info(r#"{"formats": [{"format_id": "http_mp3_128k_preview"}]}"#);
        assert_eq!(parse_soundcloud(&preview), Err(soundcloud::ERR_PROTECTED.to_string()));
    }

    #[test]
    fn detect_source_twitter() {
        assert_eq!(detect_source("https://x.com/user/status/123"), "twitter");
        assert_eq!(detect_source("https://twitter.com/user/status/123"), "twitter");
        assert_eq!(detect_source("https://netflix.com/user/status/123"), "unknown");
    }

    fn fmt(id: &str, h: Option<f64>, vcodec: &str, acodec: Option<&str>) -> YtDlpFormat {
        YtDlpFormat {
            format_id: Some(id.to_string()),
            height: h,
            fps: None,
            vcodec: Some(vcodec.to_string()),
            acodec: acodec.map(|s| s.to_string()),
            format_note: None,
            width: None,
            tbr: None,
            url: None,
        }
    }

    #[test]
    fn parse_youtube_formats_prefers_dash_video_only() {
        // 137/136 are DASH video-only (acodec="none"), 18 is muxed progressive
        let formats = vec![
            fmt("137", Some(1080.0), "avc1.640028", Some("none")),
            fmt("136", Some(720.0),  "avc1.4d401f", Some("none")),
            fmt("18",  Some(360.0),  "avc1.42001E", Some("mp4a.40.2")),
            fmt("140", None,         "none",         Some("mp4a.40.2")),
        ];
        let result = parse_youtube_formats(&formats);
        // DASH path: 1080p and 720p, muxed 360p excluded because DASH path was taken
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].quality_label.as_deref(), Some("1080p"));
        assert_eq!(result[1].quality_label.as_deref(), Some("720p"));
    }

    #[test]
    fn parse_youtube_formats_fallback_when_no_dash() {
        // Only muxed progressive formats available (e.g. YouTube restricts DASH)
        let formats = vec![
            fmt("18",  Some(360.0), "avc1.42001E", Some("mp4a.40.2")),
            fmt("133", Some(240.0), "avc1.42001E", Some("mp4a.40.2")),
            fmt("160", Some(144.0), "avc1.42001E", Some("mp4a.40.2")),
        ];
        let result = parse_youtube_formats(&formats);
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].quality_label.as_deref(), Some("360p"));
        assert_eq!(result[1].quality_label.as_deref(), Some("240p"));
        assert_eq!(result[2].quality_label.as_deref(), Some("144p"));
    }

    #[test]
    fn parse_youtube_formats_handles_float_height() {
        let formats = vec![
            fmt("137", Some(1080.0), "avc1.640028", Some("none")),
            fmt("136", Some(720.0),  "avc1.4d401f", Some("none")),
        ];
        let result = parse_youtube_formats(&formats);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].quality_label.as_deref(), Some("1080p"));
        assert_eq!(result[1].quality_label.as_deref(), Some("720p"));
    }

    #[test]
    fn parse_twitch_formats_puts_best_landscape_first() {
        // yt-dlp order: worst first, portrait versions before everything else
        let mut formats = vec![
            fmt("portrait-1080", Some(1080.0), "avc1", None),
            fmt("480", Some(480.0), "avc1", None),
            fmt("1080", Some(1080.0), "avc1", None),
        ];
        formats[0].fps = Some(60.0);
        formats[1].fps = Some(30.0);
        formats[2].fps = Some(60.0);
        let labels: Vec<_> = parse_twitch_formats(&formats)
            .into_iter()
            .map(|f| (f.format_id.unwrap(), f.quality_label.unwrap()))
            .collect();
        assert_eq!(
            labels,
            [
                ("1080".to_string(), "1080p 60fps".to_string()),
                ("480".to_string(), "480p".to_string()),
                ("portrait-1080".to_string(), "1080p 60fps (portrait)".to_string()),
            ]
        );
    }

    #[test]
    fn info_cache_expires() {
        let info = VideoInfo {
            title: "t".to_string(),
            author: "a".to_string(),
            thumbnail: None,
            duration: None,
            source: "twitch".to_string(),
            formats: vec![],
            items: vec![],
            has_audio: true,
            song: None,
        };
        let cache = InfoCache::default();
        let start = Instant::now();
        cache.insert("url", &info, start);
        assert!(cache.get("url", start + Duration::from_secs(60)).is_some());
        assert!(cache.get("other", start).is_none());
        assert!(cache.get("url", start + INFO_TTL).is_none());
    }
}
