use crate::commands::download::{
    effective_dir, extract_in_temp_dir, get_sidecar_exe, record_from, reserve_unique_path, run_with_progress, sanitize,
    validate_url,
};
use crate::commands::info::VideoInfo;
use crate::commands::settings::{build_common_args, DownloadSettings, DownloadSettingsState};
use crate::db::{self, DbConn};
use crate::sidecar;
use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

/// One photo or video of a post. Carousels have several.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MediaItem {
    /// 1-based position in the post, as expected by yt-dlp's `-I`.
    pub index: usize,
    /// Stories only: the item's own link. Its position changes as older stories expire.
    pub url: Option<String>,
    /// "photo" or "video"
    pub kind: String,
    /// Largest image. For videos: the cover.
    pub image_url: Option<String>,
    /// data: URL. Instagram's CDN forbids showing its images from another origin.
    pub preview: Option<String>,
    pub duration: Option<f64>,
    pub has_audio: bool,
}

#[derive(Deserialize)]
struct Thumbnail {
    url: Option<String>,
    width: Option<f64>,
}

#[derive(Deserialize)]
struct Format {
    format_id: Option<String>,
    acodec: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    id: Option<String>,
    title: Option<String>,
    description: Option<String>,
    channel: Option<String>,
    uploader: Option<String>,
    duration: Option<f64>,
    thumbnails: Option<Vec<Thumbnail>>,
    formats: Option<Vec<Format>>,
    entries: Option<Vec<Entry>>,
}

struct ParsedItem {
    item: MediaItem,
    preview_url: Option<String>,
}

/// Longest title we keep: it also becomes the file name (255 bytes max on most systems).
const MAX_TITLE_CHARS: usize = 60;
const PREVIEW_MIN_WIDTH: f64 = 640.0;

/// Format ID that our yt-dlp plugin gives to the photos of a story.
const PHOTO_FORMAT_ID: &str = "photo";

/// yt-dlp loads plugins from `<plugin dir>/<package>/yt_dlp_plugins/extractor/`.
const STORY_PLUGIN_PATH: &str = "stroygetter/yt_dlp_plugins/extractor/instagram_story_photos.py";
const STORY_PLUGIN: &str =
    include_str!("../../ytdlp-plugins/stroygetter/yt_dlp_plugins/extractor/instagram_story_photos.py");

/// Path segments of an instagram.com link, empty for any other link.
fn path_segments(url: &str) -> Vec<String> {
    url::Url::parse(url.trim())
        .ok()
        .filter(|u| matches!(u.host_str(), Some("instagram.com" | "www.instagram.com")))
        .and_then(|u| u.path_segments().map(|s| s.filter(|p| !p.is_empty()).map(String::from).collect()))
        .unwrap_or_default()
}

/// `/stories/<user>/` (all the current stories) or `/stories/<user>/<id>/` (that one).
#[derive(Debug, PartialEq)]
struct StoryLink {
    user: String,
    id: Option<u64>,
}

impl StoryLink {
    /// None for anything else, highlights included.
    fn parse(url: &str) -> Option<Self> {
        let segments = path_segments(url);
        let (user, id) = match segments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["stories", user] => (user, None),
            ["stories", user, id] => (user, Some(id.parse().ok()?)),
            _ => return None,
        };
        let is_username = user.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'));
        (is_username && user != "highlights").then(|| Self { user: user.to_string(), id })
    }

    /// Rebuilt link, without the tracking parameters of the pasted one.
    fn url(&self) -> String {
        match self.id {
            Some(id) => format!("https://www.instagram.com/stories/{}/{id}/", self.user),
            None => format!("https://www.instagram.com/stories/{}/", self.user),
        }
    }
}

/// yt-dlp reports Instagram's numeric IDs in the short form used by post links.
fn shortcode_to_id(shortcode: &str) -> Option<u64> {
    const CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    shortcode.chars().try_fold(0u64, |id, c| {
        id.checked_mul(64)?.checked_add(CHARS.find(c)? as u64)
    })
}

/// True for links to a post, reel or video. Profiles, stories and sound pages are not posts.
fn is_post_url(url: &str) -> bool {
    let segments = path_segments(url);
    let segments: Vec<&str> = segments.iter().map(String::as_str).collect();
    // /p/ID, /<user>/p/ID and /share/p/ID
    let is_kind = |s: &str| matches!(s, "p" | "tv" | "reel" | "reels");
    match segments.as_slice() {
        [kind, "audio", ..] if is_kind(kind) => false,
        [kind, _id, ..] if is_kind(kind) => true,
        [_, kind, _id, ..] => is_kind(kind),
        _ => false,
    }
}

fn is_cdn_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h.ends_with(".cdninstagram.com") || h.ends_with(".fbcdn.net"))
    })
}

/// Turns yt-dlp's error text into a code the UI translates. Other errors are kept as is.
fn map_error(err: String) -> String {
    let text = err.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| text.contains(n));
    if has(&["exceeded the rate-limit", "redirected to the login page", "http error 429", "http error 401", "lsd token"]) {
        "INSTAGRAM_RATE_LIMITED".to_string()
    } else if has(&["empty media response", "registered users who follow", "restricted video", "login required", "http error 404"]) {
        "INSTAGRAM_LOGIN_REQUIRED".to_string()
    } else {
        err
    }
}

/// Instagram shows stories to logged-in accounts only, and yt-dlp words every failure as a missing login.
fn map_story_error(err: String) -> String {
    let text = err.to_lowercase();
    if text.contains("content is unreachable") || text.contains("log in to access this content") {
        return "INSTAGRAM_STORY_UNAVAILABLE".to_string();
    }
    match map_error(err) {
        code if code == "INSTAGRAM_LOGIN_REQUIRED" => "INSTAGRAM_STORY_UNAVAILABLE".to_string(),
        other => other,
    }
}

/// Writes our yt-dlp plugin to disk and returns the folder for `--plugin-dirs`.
fn install_story_plugin(app_data_dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let dir = app_data_dir.join("ytdlp-plugins");
    let file = dir.join(STORY_PLUGIN_PATH);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&file, STORY_PLUGIN)?;
    Ok(dir)
}

fn has_cookies(settings: &DownloadSettings) -> bool {
    settings.use_cookies && !settings.cookies_browser.is_empty()
}

fn parse_item(entry: &Entry, index: usize) -> Option<ParsedItem> {
    let mut images: Vec<(f64, &str)> = entry
        .thumbnails
        .iter()
        .flatten()
        .filter_map(|t| Some((t.width.unwrap_or(0.0), t.url.as_deref()?)))
        .filter(|(_, url)| is_cdn_url(url))
        .collect();
    images.sort_by(|a, b| a.0.total_cmp(&b.0));

    let largest = images.last().map(|(_, url)| url.to_string());
    let preview_url = images
        .iter()
        .find(|(width, _)| *width >= PREVIEW_MIN_WIDTH)
        .map(|(_, url)| url.to_string())
        .or_else(|| largest.clone());

    let formats = entry.formats.as_deref().unwrap_or_default();
    let is_video = formats.iter().any(|f| f.format_id.as_deref() != Some(PHOTO_FORMAT_ID));
    if !is_video && largest.is_none() {
        return None;
    }
    Some(ParsedItem {
        item: MediaItem {
            index,
            url: None,
            kind: if is_video { "video" } else { "photo" }.to_string(),
            image_url: largest,
            preview: None,
            duration: entry.duration,
            // Codecs are often unknown: only an explicit "none" means silent.
            has_audio: formats.iter().any(|f| f.acodec.as_deref() != Some("none")),
        },
        preview_url,
    })
}

/// First caption line, else yt-dlp's generic "Video by <user>".
fn post_title(post: &Entry) -> String {
    post.description
        .as_deref()
        .and_then(|d| d.lines().map(str::trim).find(|l| !l.is_empty()))
        .or(post.title.as_deref())
        .unwrap_or("Instagram")
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse_items(post: &Entry) -> Vec<ParsedItem> {
    match &post.entries {
        Some(entries) => entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| parse_item(e, i + 1))
            .collect(),
        None => parse_item(post, 1).into_iter().collect(),
    }
}

fn parse_story_items(story: &Entry, link: &StoryLink) -> Vec<ParsedItem> {
    let single = std::slice::from_ref(story);
    let entries = story.entries.as_deref().unwrap_or(single);
    entries
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            let id = link.id.or_else(|| shortcode_to_id(entry.id.as_deref()?))?;
            let mut parsed = parse_item(entry, i + 1)?;
            parsed.item.url = Some(StoryLink { user: link.user.clone(), id: Some(id) }.url());
            Some(parsed)
        })
        .collect()
}

/// Downloads an image from Instagram's CDN. Returns its bytes and MIME type.
async fn fetch_image(url: &str) -> Result<(Vec<u8>, String), String> {
    if !is_cdn_url(url) {
        return Err("Not an Instagram image URL".to_string());
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let res = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("Instagram image: HTTP {}", res.status().as_u16()));
    }
    let mime = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or_default()
        .to_string();
    if !mime.starts_with("image/") {
        return Err(format!("Instagram image: unexpected type {mime:?}"));
    }
    let bytes = res.bytes().await.map_err(|e| e.to_string())?;
    Ok((bytes.to_vec(), mime))
}

fn extension_for(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/heic" => "heic",
        _ => "jpg",
    }
}

/// Fills in the previews, all at once. A missing preview is not an error.
async fn load_previews(parsed: Vec<ParsedItem>) -> Vec<MediaItem> {
    let tasks: Vec<_> = parsed
        .into_iter()
        .map(|ParsedItem { mut item, preview_url }| {
            tokio::spawn(async move {
                if let Some(url) = preview_url {
                    match fetch_image(&url).await {
                        Ok((bytes, mime)) => {
                            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                            item.preview = Some(format!("data:{mime};base64,{b64}"));
                        }
                        Err(e) => log::warn!("instagram: preview {} failed — {e}", item.index),
                    }
                }
                item
            })
        })
        .collect();

    let mut items = Vec::with_capacity(tasks.len());
    for task in tasks {
        if let Ok(item) = task.await {
            items.push(item);
        }
    }
    items
}

/// Instagram branch of `fetch_video_info`.
pub async fn fetch_post(
    app: &AppHandle,
    settings: &DownloadSettings,
    url: &str,
) -> Result<VideoInfo, String> {
    if let Some(link) = StoryLink::parse(url) {
        return fetch_story(app, settings, &link).await;
    }
    if !is_post_url(url) {
        return Err("INSTAGRAM_UNSUPPORTED".to_string());
    }
    let mut args = build_common_args(settings);
    args.extend([
        "-J".to_string(),
        // Photos have no video format: still return their images
        "--ignore-no-formats-error".to_string(),
        url.trim().to_string(),
    ]);
    let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = sidecar::run_sidecar(app, "yt-dlp", &args_ref, None)
        .await
        .map_err(map_error)?;

    let post: Entry = serde_json::from_str(output.stdout.trim())
        .map_err(|e| format!("failed to parse yt-dlp output: {e}"))?;
    let items = load_previews(parse_items(&post)).await;
    let first = items.first().ok_or("INSTAGRAM_LOGIN_REQUIRED")?;
    log::info!("instagram: {} item(s) url={url}", items.len());

    Ok(VideoInfo {
        title: post_title(&post),
        author: post.channel.or(post.uploader).unwrap_or_default(),
        thumbnail: first.preview.clone(),
        duration: first.duration.map(f64::round),
        source: "instagram".to_string(),
        formats: vec![],
        song: None,
        has_audio: first.has_audio,
        items,
    })
}

async fn fetch_story(
    app: &AppHandle,
    settings: &DownloadSettings,
    link: &StoryLink,
) -> Result<VideoInfo, String> {
    // Never works without an account: don't spend a request on it
    if !has_cookies(settings) {
        return Err("INSTAGRAM_STORY_NEEDS_COOKIES".to_string());
    }
    let url = link.url();
    let mut args = build_common_args(settings);
    let plugin_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| install_story_plugin(&dir).map_err(|e| e.to_string()));
    match plugin_dir {
        Ok(dir) => args.extend(["--plugin-dirs".to_string(), dir.to_string_lossy().into_owned()]),
        // Videos still work without it
        Err(e) => log::warn!("instagram: story photos unavailable — {e}"),
    }
    // --no-playlist: a link to one story means that story, not all of them
    args.extend(["-J", "--ignore-no-formats-error", "--no-playlist", url.as_str()].map(String::from));
    let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = sidecar::run_sidecar(app, "yt-dlp", &args_ref, None)
        .await
        .map_err(map_story_error)?;

    // yt-dlp prints "null" when that story is gone
    let story: Option<Entry> = serde_json::from_str(output.stdout.trim())
        .map_err(|e| format!("failed to parse yt-dlp output: {e}"))?;
    let story = story.ok_or("INSTAGRAM_STORY_UNAVAILABLE")?;
    let items = load_previews(parse_story_items(&story, link)).await;
    let first = items.first().ok_or("INSTAGRAM_STORY_UNAVAILABLE")?;
    log::info!("instagram: {} story item(s)", items.len());

    Ok(VideoInfo {
        title: format!("Story by {}", link.user),
        author: link.user.clone(),
        thumbnail: first.preview.clone(),
        duration: first.duration.map(f64::round),
        source: "instagram".to_string(),
        formats: vec![],
        song: None,
        has_audio: first.has_audio,
        items,
    })
}

fn video_args(url: &str, item: usize, audio_only: bool, ffmpeg: Option<String>, out: &str) -> Vec<String> {
    let mut args: Vec<String> = if audio_only {
        ["-f", "ba/b", "-x", "--audio-format", "mp3", "--audio-quality", "192K"].map(String::from).to_vec()
    } else {
        // H.264 first: Instagram's VP9 renditions don't play everywhere
        ["-f", "bv*+ba/b/bv*", "-S", "vcodec:h264,res,acodec:aac", "--merge-output-format", "mp4"]
            .map(String::from)
            .to_vec()
    };
    // out already exists as an empty reservation placeholder — without this,
    // yt-dlp treats it as "already downloaded" and skips the real download.
    args.push("--force-overwrites".to_string());
    args.extend(["-I".to_string(), item.to_string()]);
    if let Some(ffmpeg) = ffmpeg {
        args.extend(["--ffmpeg-location".to_string(), ffmpeg]);
    }
    args.extend(["-o".to_string(), out.to_string(), url.trim().to_string()]);
    args
}

/// Saves one item of a post. `kind`: "video" (MP4), "audio" (MP3) or "photo".
#[tauri::command]
pub async fn download_instagram(
    app: AppHandle,
    dl_settings: State<'_, DownloadSettingsState>,
    url: String,
    item: usize,
    kind: String,
    image_url: Option<String>,
    title: String,
    author: String,
) -> Result<String, String> {
    let settings = dl_settings.0.lock().map_err(|e| e.to_string())?.clone();
    validate_url(&url)?;
    // Stories are downloaded through the link of the item, see MediaItem::url
    let is_story = matches!(StoryLink::parse(&url), Some(StoryLink { id: Some(_), .. }));
    if !is_story && !is_post_url(&url) {
        return Err("INSTAGRAM_UNSUPPORTED".to_string());
    }
    let dir = effective_dir(settings.download_dir.as_deref());
    let safe = Some(sanitize(&title)).filter(|s| !s.is_empty()).unwrap_or_else(|| "Instagram".to_string());
    log::info!("download_instagram: start url={url} item={item} kind={kind}");

    let out = match kind.as_str() {
        "photo" => {
            let (bytes, mime) = fetch_image(image_url.as_deref().unwrap_or_default()).await?;
            let out = reserve_unique_path(&dir.join(format!("{safe}.{}", extension_for(&mime))))?;
            if let Err(e) = std::fs::write(&out, bytes) {
                let _ = std::fs::remove_file(&out);
                return Err(e.to_string());
            }
            out
        }
        "video" | "audio" => {
            let audio_only = kind == "audio";
            let ext = if audio_only { "mp3" } else { "mp4" };
            let out = reserve_unique_path(&dir.join(format!("{safe}.{ext}")))?;
            let download = |path: String| {
                let mut args = video_args(&url, item, audio_only, get_sidecar_exe("ffmpeg"), &path);
                if is_story {
                    args.insert(0, "--no-playlist".to_string());
                }
                let (app, settings) = (&app, &settings);
                async move {
                    run_with_progress(app, "yt-dlp", args, "downloading", settings).await?;
                    // yt-dlp succeeds without writing anything when the story has expired since the lookup
                    if is_story && std::fs::metadata(&path).map_or(0, |m| m.len()) == 0 {
                        return Err("INSTAGRAM_STORY_UNAVAILABLE".to_string());
                    }
                    Ok(())
                }
            };
            let result = if audio_only {
                extract_in_temp_dir(&out, download).await
            } else {
                download(out.to_string_lossy().to_string()).await
            };
            if let Err(e) = result {
                let _ = std::fs::remove_file(&out);
                log::error!("download_instagram: failed — {e}");
                return Err(if is_story { map_story_error(e) } else { map_error(e) });
            }
            out
        }
        other => return Err(format!("Unknown kind: {other}")),
    };

    let out_str = out.to_string_lossy().to_string();
    log::info!("download_instagram: complete → {out_str}");
    let db = app.state::<DbConn>();
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    // No thumbnail: Instagram's image links expire and can't be shown from the app.
    db::insert(&conn, &record_from(&url, &title, &author, None, &format!("instagram-{kind}"), &out_str))
        .map_err(|e| e.to_string())?;
    Ok(out_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(json: &str) -> Entry {
        serde_json::from_str(json).unwrap()
    }

    const THUMBS: &str = r#""thumbnails":[
        {"url":"https://scontent.cdninstagram.com/s.jpg","width":320},
        {"url":"https://scontent.cdninstagram.com/l.jpg","width":1440},
        {"url":"https://scontent.cdninstagram.com/m.jpg","width":640}]"#;

    #[test]
    fn accepts_post_urls_only() {
        for url in [
            "https://www.instagram.com/p/Chunk8-jurw/",
            "https://instagram.com/reel/Chunk8-jurw?igsh=abc",
            "https://www.instagram.com/reels/Chunk8-jurw/",
            "https://www.instagram.com/tv/BkfuX9UB-eK/",
            "https://www.instagram.com/some.user_1/reel/CWqAgUZgCku/",
            "https://www.instagram.com/share/reel/BAabc_123",
        ] {
            assert!(is_post_url(url), "{url}");
        }
        for url in [
            "https://www.instagram.com/nasa/",
            "https://www.instagram.com/stories/nasa/123/",
            "https://www.instagram.com/reels/audio/123/",
            "https://instagram.com.evil.com/p/abc/",
            "not a url",
        ] {
            assert!(!is_post_url(url), "{url}");
        }
    }

    #[test]
    fn parses_a_mixed_carousel() {
        let post = entry(&format!(
            r#"{{"title":"Post by nasa","description":"\n  Hello  \nworld","entries":[
                {{"formats":[],{THUMBS}}},
                {{"formats":[],"thumbnails":[]}},
                {{"formats":[{{"acodec":null}}],"duration":12.3,{THUMBS}}}]}}"#
        ));
        let items = parse_items(&post);
        assert_eq!(post_title(&post), "Hello");
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].item.index, items[0].item.kind.as_str()), (1, "photo"));
        // The unusable second entry must not shift the position given to yt-dlp
        assert_eq!((items[1].item.index, items[1].item.kind.as_str()), (3, "video"));
        assert!(items[1].item.has_audio);
        assert!(items[0].item.image_url.as_deref().unwrap().ends_with("l.jpg"));
        assert!(items[0].preview_url.as_deref().unwrap().ends_with("m.jpg"));
    }

    #[test]
    fn parses_a_single_silent_video() {
        let post = entry(&format!(r#"{{"title":"Video by nasa","formats":[{{"acodec":"none"}}],{THUMBS}}}"#));
        let items = parse_items(&post);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].item.kind, "video");
        assert!(!items[0].item.has_audio);
        assert_eq!(post_title(&post), "Video by nasa");
    }

    #[test]
    fn recognizes_story_links() {
        let link = |user: &str, id| Some(StoryLink { user: user.to_string(), id });
        for (url, expected) in [
            ("https://www.instagram.com/stories/nasa/", link("nasa", None)),
            (
                "https://instagram.com/stories/some.user_1/3570766765028588805?utm_source=ig_story_item_share&igsh=x",
                link("some.user_1", Some(3570766765028588805)),
            ),
            ("https://www.instagram.com/stories/highlights/18090946048123978/", None),
            ("https://www.instagram.com/stories/highlights/", None),
            ("https://www.instagram.com/stories/", None),
            ("https://www.instagram.com/stories/nasa/not-an-id/", None),
            ("https://www.instagram.com/p/abc/", None),
            ("https://evil.com/stories/nasa/", None),
        ] {
            assert_eq!(StoryLink::parse(url), expected, "{url}");
        }
        assert_eq!(
            StoryLink::parse("https://instagram.com/stories/nasa/12?igsh=x").unwrap().url(),
            "https://www.instagram.com/stories/nasa/12/"
        );
    }

    #[test]
    fn decodes_shortcodes() {
        // Pair produced by yt-dlp
        assert_eq!(shortcode_to_id("DGN6XQ9TL0F"), Some(3570766765028588805));
        assert_eq!(shortcode_to_id("not valid"), None);
        assert_eq!(shortcode_to_id(&"_".repeat(20)), None);
    }

    #[test]
    fn parses_stories_with_a_link_for_each_item() {
        let story = entry(&format!(
            r#"{{"title":"Story by nasa","entries":[
                {{"id":"DGN6XQ9TL0F","formats":[{{"format_id":"photo","acodec":"none"}}],{THUMBS}}},
                {{"id":"DGN6XQ9TL0G","formats":[{{"format_id":"0"}}],"duration":12.5,{THUMBS}}}]}}"#
        ));
        let link = StoryLink::parse("https://www.instagram.com/stories/nasa/").unwrap();
        let items: Vec<MediaItem> = parse_story_items(&story, &link).into_iter().map(|p| p.item).collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].kind, "photo");
        assert!(items[0].image_url.as_deref().unwrap().ends_with("l.jpg"));
        assert_eq!(items[0].url.as_deref(), Some("https://www.instagram.com/stories/nasa/3570766765028588805/"));
        assert_eq!(items[1].kind, "video");
        assert!(items[1].has_audio);
        assert_eq!(items[1].url.as_deref(), Some("https://www.instagram.com/stories/nasa/3570766765028588806/"));
    }

    #[test]
    fn maps_story_errors() {
        for err in [
            "ERROR: [instagram:story] You need to log in to access this content. Use --cookies",
            "ERROR: [instagram:story] 1: This content is unreachable. Use --cookies",
            "INSTAGRAM_STORY_UNAVAILABLE",
        ] {
            assert_eq!(map_story_error(err.into()), "INSTAGRAM_STORY_UNAVAILABLE");
        }
        assert_eq!(map_story_error("ERROR: HTTP Error 429: Too Many Requests".into()), "INSTAGRAM_RATE_LIMITED");
        assert_eq!(map_story_error("could not find chrome cookies database".into()), "could not find chrome cookies database");
    }

    #[test]
    fn installs_the_plugin_where_ytdlp_looks_for_it() {
        let data_dir = std::env::temp_dir().join(format!("stroygetter_test_{}", uuid::Uuid::new_v4().simple()));
        let plugin_dir = install_story_plugin(&data_dir).unwrap();
        let file = plugin_dir.join("stroygetter/yt_dlp_plugins/extractor/instagram_story_photos.py");
        assert_eq!(std::fs::read_to_string(file).unwrap(), STORY_PLUGIN);
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn long_captions_fit_in_a_file_name() {
        let post = entry(&format!(r#"{{"description":"{}"}}"#, "é".repeat(500)));
        assert_eq!(post_title(&post).chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn only_fetches_from_the_instagram_cdn() {
        assert!(is_cdn_url("https://scontent-cdg4-1.cdninstagram.com/a.jpg"));
        assert!(is_cdn_url("https://instagram.fcdg1-1.fna.fbcdn.net/a.jpg"));
        assert!(!is_cdn_url("http://scontent.cdninstagram.com/a.jpg"));
        assert!(!is_cdn_url("https://evilcdninstagram.com/a.jpg"));
        assert!(!is_cdn_url("https://127.0.0.1/a.jpg"));
    }

    #[test]
    fn maps_known_errors_to_codes() {
        assert_eq!(
            map_error("ERROR: You have exceeded the rate-limit for accessing posts anonymously".into()),
            "INSTAGRAM_RATE_LIMITED"
        );
        assert_eq!(
            map_error("ERROR: Instagram sent an empty media response".into()),
            "INSTAGRAM_LOGIN_REQUIRED"
        );
        assert_eq!(map_error("spawn error".into()), "spawn error");
    }

    #[test]
    fn video_args_target_one_item() {
        let args = video_args("https://www.instagram.com/p/x/", 3, false, None, "/tmp/a.mp4");
        assert!(args.windows(2).any(|w| w[0] == "-I" && w[1] == "3"));
        assert!(args.contains(&"--force-overwrites".to_string()));
        assert_eq!(args.last().unwrap(), "https://www.instagram.com/p/x/");
    }
}
