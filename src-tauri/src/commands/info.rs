use crate::commands::settings::{build_common_args, build_youtube_args, DownloadSettingsState};
use crate::sidecar;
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

/// One photo or video of a post that holds several.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaItem {
    /// 1-based position in the post
    pub index: usize,
    /// "photo" or "video"
    pub kind: String,
    pub preview: Option<String>,
    /// Photos and GIFs: the file itself
    pub file_url: Option<String>,
    /// Videos: link to give to `download_twitter`
    pub video_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoInfo {
    pub title: String,
    pub author: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
    pub source: String,
    pub formats: Vec<FormatEntry>,
    /// false = silent source (GIFs on X), the frontend hides the audio option
    #[serde(rename = "hasAudio")]
    pub has_audio: bool,
    /// Posts with photos (X only). Empty = single video, described by `formats`.
    pub items: Vec<MediaItem>,
}

const INFO_TTL: Duration = Duration::from_secs(10 * 60);

/// TikTok / Twitch / X metadata of the last few minutes, so reopening a link does not run
/// yt-dlp again. In memory only: thumbnail URLs expire.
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
struct YtDlpInfo {
    title: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
    formats: Option<Vec<YtDlpFormat>>,
}

fn detect_source(url: &str) -> &'static str {
    if url.contains("youtube.com") || url.contains("youtu.be") {
        "youtube"
    } else if url.contains("tiktok.com") {
        "tiktok"
    } else if url.contains("twitch.tv") || url.contains("clips.twitch.tv") {
        "twitch"
    } else if twitter::is_twitter_url(url) {
        "twitter"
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

#[tauri::command]
pub async fn fetch_video_info(
    app: AppHandle,
    dl_settings: State<'_, DownloadSettingsState>,
    cache: State<'_, InfoCache>,
    url: String,
) -> Result<VideoInfo, String> {
    let source = detect_source(&url);
    let url = if source == "twitter" {
        twitter::canonical_url(&url).ok_or_else(|| "TWITTER_UNSUPPORTED_URL".to_string())?
    } else {
        url
    };
    let cacheable = matches!(source, "tiktok" | "twitch" | "twitter");
    if cacheable {
        if let Some(info) = cache.get(&url, Instant::now()) {
            log::info!("fetch_video_info: cache hit url={url}");
            return Ok(info);
        }
    }

    let mut photo_error = None;
    if source == "twitter" {
        match twitter::fetch_photo_post(&url).await {
            Ok(Some(post)) => {
                log::info!("fetch_video_info: X post with {} item(s) url={url}", post.items.len());
                let info = VideoInfo {
                    title: post.title,
                    author: post.author,
                    thumbnail: post.items.first().and_then(|item| item.preview.clone()),
                    duration: None,
                    source: source.to_string(),
                    formats: vec![],
                    has_audio: false,
                    items: post.items,
                };
                cache.insert(&url, &info, Instant::now());
                return Ok(info);
            }
            Ok(None) => {}
            // Videos don't depend on this lookup
            Err(e) => {
                log::warn!("fetch_video_info: X photo lookup failed — {e}");
                photo_error = Some(e);
            }
        }
    }

    let settings = dl_settings.0.lock().map_err(|e| e.to_string())?.clone();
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
    args.extend([
        "--dump-json".to_string(),
        "--no-playlist".to_string(),
        url.clone(),
    ]);
    let args_ref: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let output = sidecar::run_sidecar(&app, "yt-dlp", &args_ref, None)
        .await
        // Kept in the error report: a photo post then fails as "no video"
        .map_err(|e| match photo_error {
            Some(photo_error) => format!("{e}\nX photo lookup failed: {photo_error}"),
            None => e,
        })?;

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

    let video = VideoInfo {
        title: info.title.unwrap_or_else(|| "Unknown".to_string()),
        author: info
            .channel
            .or(info.uploader)
            .unwrap_or_else(|| "Unknown".to_string()),
        thumbnail: info.thumbnail,
        duration: info.duration,
        source: source.to_string(),
        formats,
        has_audio,
        items: vec![],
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
            has_audio: true,
            items: vec![],
        };
        let cache = InfoCache::default();
        let start = Instant::now();
        cache.insert("url", &info, start);
        assert!(cache.get("url", start + Duration::from_secs(60)).is_some());
        assert!(cache.get("other", start).is_none());
        assert!(cache.get("url", start + INFO_TTL).is_none());
    }
}
