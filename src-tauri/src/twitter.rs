//! X (Twitter) support: URL parsing, yt-dlp arguments and format list.
//!
//! Works without an X account: X serves public posts to logged-out visitors, but hides
//! protected accounts and most age-restricted posts. Those need the browser cookies setting.

use crate::commands::info::{FormatEntry, MediaItem, YtDlpFormat};
use serde::Deserialize;
use std::time::Duration;

const HOSTS: [&str; 8] = [
    "x.com",
    "www.x.com",
    "m.x.com",
    "mobile.x.com",
    "twitter.com",
    "www.twitter.com",
    "m.twitter.com",
    "mobile.twitter.com",
];

fn split_host(url: &str) -> Option<(String, &str)> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    Some((rest[..end].to_ascii_lowercase(), &rest[end..]))
}

/// Any link to X, including the ones we can't download (profiles, Spaces, broadcasts…).
pub fn is_twitter_url(url: &str) -> bool {
    split_host(url).is_some_and(|(host, _)| HOSTS.contains(&host.as_str()))
}

fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit())
}

/// Canonical URL of a post, or `None` when the link isn't a post.
///
/// `/video/N` selects the Nth media of the post and is kept. `/video/1` is dropped: it is the
/// default anyway, and yt-dlp rejects it on GIF posts. `/photo/N` too: a post with photos is
/// shown whole.
pub fn canonical_url(url: &str) -> Option<String> {
    let (host, rest) = split_host(url)?;
    if !HOSTS.contains(&host.as_str()) {
        return None;
    }
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let (id, media) = match segments.as_slice() {
        ["i", "web", "status", id, media @ ..] => (*id, media),
        [_, "status", id, media @ ..] => (*id, media),
        _ => return None,
    };
    if !is_id(id) {
        return None;
    }
    let base = format!("https://x.com/i/status/{id}");
    match media {
        [] => Some(base),
        [kind @ ("video" | "photo"), index] => match index.parse::<u8>().ok()? {
            n if *kind == "video" && n > 1 => Some(format!("{base}/video/{n}")),
            _ => Some(base),
        },
        _ => None,
    }
}

/// Args for every yt-dlp call on X.
///
/// Only the `twitter` extractor may run: without this, yt-dlp follows the links found in a
/// post that has no video, and would download from whatever site the post points to.
pub fn build_args() -> Vec<String> {
    [
        "--use-extractors",
        "twitter",
        "--no-playlist",
        // A post can hold several videos: take the first one unless the URL selects another
        "--playlist-items",
        "1",
    ]
    .map(String::from)
    .to_vec()
}

fn is_hls(format_id: &str) -> bool {
    format_id.starts_with("hls-")
}

/// Portrait videos are 720x1280: the short side is what people call "720p".
fn resolution(f: &YtDlpFormat) -> u32 {
    match (f.width, f.height) {
        (Some(w), Some(h)) => w.min(h) as u32,
        (None, Some(h)) => h as u32,
        _ => 0,
    }
}

/// One entry per resolution, best first.
pub fn parse_formats(formats: &[YtDlpFormat]) -> Vec<FormatEntry> {
    // Plain MP4 files already contain the audio; HLS needs a second stream and a merge
    let rank = |f: &YtDlpFormat| {
        let hls = f.format_id.as_deref().is_some_and(is_hls);
        (!hls, f.tbr.unwrap_or(0.0))
    };

    let mut best: std::collections::BTreeMap<u32, &YtDlpFormat> = Default::default();
    for f in formats {
        if f.format_id.is_none() || f.vcodec.as_deref() == Some("none") {
            continue;
        }
        let entry = best.entry(resolution(f)).or_insert(f);
        if rank(f) > rank(entry) {
            *entry = f;
        }
    }

    best.into_iter()
        .rev()
        .map(|(res, f)| FormatEntry {
            itag: None,
            format_id: f.format_id.clone(),
            // GIFs come as a single file with no announced resolution
            quality_label: Some(if res > 0 { format!("{res}p") } else { "Original".to_string() }),
        })
        .collect()
}

/// X converts GIFs to silent MP4 files, served from /tweet_video/.
pub fn is_gif(formats: &[YtDlpFormat]) -> bool {
    !formats.is_empty()
        && formats
            .iter()
            .all(|f| f.url.as_deref().is_some_and(|u| u.contains("/tweet_video/")))
}

/// yt-dlp `-f` value. HLS video streams have no sound, so the audio stream is added.
/// "best" is for the videos listed next to photos, where there is no quality picker.
pub fn format_selector(format_id: &str) -> String {
    if format_id == "best" {
        "bestvideo*+bestaudio/best".to_string()
    } else if is_hls(format_id) {
        format!("{format_id}+bestaudio/{format_id}")
    } else {
        format_id.to_string()
    }
}

// ── Photos ────────────────────────────────────────────────────────────────────
//
// yt-dlp only knows about videos, so the media list comes from the public endpoint behind
// X's embedded posts. It needs no account, and hides protected and age-restricted posts.

const POST_ENDPOINT: &str = "https://cdn.syndication.twimg.com/tweet-result";
/// Longest title we keep: it also becomes the file name (255 bytes max on most systems).
const MAX_TITLE_CHARS: usize = 60;

#[derive(Deserialize)]
struct Variant {
    url: Option<String>,
}

#[derive(Deserialize)]
struct MediaVideo {
    #[serde(default)]
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
struct PostMedia {
    #[serde(rename = "type")]
    kind: Option<String>,
    media_url_https: Option<String>,
    video_info: Option<MediaVideo>,
}

#[derive(Deserialize)]
struct PostUser {
    name: Option<String>,
}

#[derive(Deserialize)]
struct SyndicationPost {
    text: Option<String>,
    user: Option<PostUser>,
    #[serde(default, rename = "mediaDetails")]
    media: Vec<PostMedia>,
}

pub struct PhotoPost {
    pub title: String,
    pub author: String,
    pub items: Vec<MediaItem>,
}

/// Same formula as X's embed script:
/// `((id / 1e15) * Math.PI).toString(36).replace(/(0+|\.)/g, "")`
fn syndication_token(id: &str) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let value = id.parse::<f64>().unwrap_or(0.0) / 1e15 * std::f64::consts::PI;
    let mut digits: Vec<usize> = Vec::new();

    let mut integer = value.trunc() as usize;
    while integer > 0 {
        digits.insert(0, integer % 36);
        integer /= 36;
    }

    // Like JavaScript, stop once the digits identify the number: `delta` is its precision
    let mut fraction = value.fract();
    let mut delta = ((value.next_up() - value) / 2.0).max(f64::MIN_POSITIVE);
    while fraction >= delta {
        fraction *= 36.0;
        delta *= 36.0;
        digits.push(fraction.trunc() as usize);
        fraction = fraction.fract();
        if fraction > 0.5 && fraction + delta > 1.0 {
            // Round up, carrying over full digits
            while digits.last() == Some(&35) {
                digits.pop();
            }
            if let Some(last) = digits.last_mut() {
                *last += 1;
            }
            break;
        }
    }

    digits.into_iter().filter(|d| *d != 0).map(|d| DIGITS[d] as char).collect()
}

fn is_file_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// (id, extension) of a photo such as https://pbs.twimg.com/media/ID.jpg
fn photo_parts(url: &str) -> Option<(&str, &str)> {
    let (id, ext) = url.strip_prefix("https://pbs.twimg.com/media/")?.split_once('.')?;
    (is_file_name(id) && matches!(ext, "jpg" | "png" | "webp")).then_some((id, ext))
}

fn is_gif_url(url: &str) -> bool {
    url.strip_prefix("https://video.twimg.com/tweet_video/")
        .and_then(|f| f.strip_suffix(".mp4"))
        .is_some_and(is_file_name)
}

fn sized_photo(id: &str, ext: &str, size: &str) -> String {
    format!("https://pbs.twimg.com/media/{id}?format={ext}&name={size}")
}

fn parse_item(media: &PostMedia, index: usize, post_url: &str) -> Option<MediaItem> {
    let cover = media.media_url_https.clone();
    let (kind, preview, file_url) = match media.kind.as_deref()? {
        "photo" => {
            let url = cover?;
            let (id, ext) = photo_parts(&url)?;
            ("photo", Some(sized_photo(id, ext, "medium")), Some(url.clone()))
        }
        // yt-dlp refuses `/video/N` links on GIFs, so their file is downloaded directly
        "animated_gif" => {
            let variants = &media.video_info.as_ref()?.variants;
            let url = variants.iter().filter_map(|v| v.url.clone()).find(|u| is_gif_url(u))?;
            ("video", cover, Some(url))
        }
        "video" => ("video", cover, None),
        _ => return None,
    };
    let video_url = file_url.is_none().then(|| format!("{post_url}/video/{index}"));
    Some(MediaItem { index, kind: kind.to_string(), preview, file_url, video_url })
}

/// Post text without the t.co links X appends for its media.
fn clean_text(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| !word.starts_with("https://t.co/"))
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// `None` when the post has no photo: videos alone get the quality and MP3 picker.
fn parse_post(post: SyndicationPost, post_url: &str) -> Option<PhotoPost> {
    let items: Vec<MediaItem> = post
        .media
        .iter()
        .enumerate()
        .filter_map(|(i, media)| parse_item(media, i + 1, post_url))
        .collect();
    if !items.iter().any(|item| item.kind == "photo") {
        return None;
    }
    let author = post.user.and_then(|u| u.name).unwrap_or_default();
    let text = clean_text(post.text.as_deref().unwrap_or_default());
    let title: String = text.chars().take(MAX_TITLE_CHARS).collect();
    let title = if title.is_empty() { author.clone() } else { title.trim().to_string() };
    Some(PhotoPost { title, author, items })
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("Mozilla/5.0")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

/// The photos of a post, with its videos if it mixes both. `url` is a canonical URL.
/// `None` when it has no photo, or when the link points at one of its videos.
pub async fn fetch_photo_post(url: &str) -> Result<Option<PhotoPost>, String> {
    let Some((_, id)) = url.rsplit_once("/status/").filter(|(_, id)| is_id(id)) else {
        return Ok(None);
    };
    let res = http_client()?
        .get(format!("{POST_ENDPOINT}?id={id}&token={}", syndication_token(id)))
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    if !res.status().is_success() {
        return Err(format!("X embed endpoint: HTTP {}", res.status().as_u16()));
    }
    let post = res.json::<SyndicationPost>().await.map_err(|e| e.to_string())?;
    Ok(parse_post(post, url))
}

/// Downloads a photo or a GIF of a post. Returns its bytes and file extension.
pub async fn fetch_file(url: &str) -> Result<(Vec<u8>, String), String> {
    let (candidates, ext) = match photo_parts(url) {
        // "orig" is the uploaded size. X does not have it for every photo.
        Some((id, ext)) => (vec![sized_photo(id, ext, "orig"), sized_photo(id, ext, "large")], ext),
        None if is_gif_url(url) => (vec![url.to_string()], "mp4"),
        None => return Err("Not a photo or GIF from X".to_string()),
    };
    let client = http_client()?;
    let mut status = 0;
    for candidate in candidates {
        let res = client.get(candidate).send().await.map_err(|e| e.without_url().to_string())?;
        if res.status().is_success() {
            let bytes = res.bytes().await.map_err(|e| e.to_string())?;
            return Ok((bytes.to_vec(), ext.to_string()));
        }
        status = res.status().as_u16();
    }
    Err(format!("X media: HTTP {status}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn syndication_token_matches_the_embed_script() {
        // Values computed with the JavaScript formula
        for (id, token) in [
            ("665052190608723968", "1m1bmpg2m2t"),
            ("266031293945503744", "n7rfhxzwhkd"),
            ("1875050000000000001", "4jmn5q1k7te"),
            ("20", "6dq1a2xwd93"),
        ] {
            assert_eq!(syndication_token(id), token, "{id}");
        }
    }

    fn post(json: &str) -> Option<PhotoPost> {
        parse_post(serde_json::from_str(json).unwrap(), CANONICAL)
    }

    #[test]
    fn parse_post_lists_media_by_position() {
        let post = post(
            r#"{"text": "Tom &amp; Jerry\n https://t.co/abc", "user": {"name": "Demo"}, "mediaDetails": [
                {"type": "photo", "media_url_https": "https://pbs.twimg.com/media/Abc-1.jpg"},
                {"type": "video", "media_url_https": "https://pbs.twimg.com/ext_tw_video_thumb/1/a.jpg"},
                {"type": "animated_gif", "media_url_https": "https://pbs.twimg.com/tweet_video_thumb/G.jpg",
                 "video_info": {"variants": [{"url": "https://video.twimg.com/tweet_video/G.mp4"}]}}
            ]}"#,
        )
        .unwrap();
        assert_eq!((post.title.as_str(), post.author.as_str()), ("Tom & Jerry", "Demo"));
        let items: Vec<_> = post
            .items
            .iter()
            .map(|i| (i.index, i.kind.as_str(), i.file_url.as_deref()))
            .collect();
        assert_eq!(
            items,
            [
                (1, "photo", Some("https://pbs.twimg.com/media/Abc-1.jpg")),
                (2, "video", None),
                (3, "video", Some("https://video.twimg.com/tweet_video/G.mp4")),
            ]
        );
        assert_eq!(post.items[1].video_url, Some(format!("{CANONICAL}/video/2")));
        assert!(post.items[2].video_url.is_none());
    }

    #[test]
    fn parse_post_leaves_posts_without_photos_to_yt_dlp() {
        assert!(post(r#"{"mediaDetails": [{"type": "video"}]}"#).is_none());
        assert!(post(r#"{"text": "hello"}"#).is_none());
        // Answer for a post hidden from logged-out visitors
        assert!(post(r#"{"__typename": "TweetTombstone", "tombstone": {}}"#).is_none());
    }

    #[test]
    fn only_media_of_posts_can_be_downloaded() {
        assert_eq!(photo_parts("https://pbs.twimg.com/media/Abc-1_x.png"), Some(("Abc-1_x", "png")));
        assert!(is_gif_url("https://video.twimg.com/tweet_video/G.mp4"));
        for url in [
            "http://pbs.twimg.com/media/a.jpg",
            "https://pbs.twimg.com.evil.com/media/a.jpg",
            "https://pbs.twimg.com/media/../x/a.jpg",
            "https://pbs.twimg.com/media/a.jpg?x=1",
            "https://pbs.twimg.com/media/a.svg",
            "https://video.twimg.com/ext_tw_video/1/a.mp4",
            "https://video.twimg.com/tweet_video/../a.mp4",
        ] {
            assert!(photo_parts(url).is_none() && !is_gif_url(url), "{url}");
        }
    }


    const CANONICAL: &str = "https://x.com/i/status/665052190608723968";

    #[test]
    fn canonical_url_gives_one_url_per_post() {
        for url in [
            "https://x.com/starwars/status/665052190608723968",
            "https://twitter.com/starwars/status/665052190608723968?s=20&t=abc",
            "https://mobile.twitter.com/starwars/status/665052190608723968/",
            "https://x.com/i/web/status/665052190608723968#m",
            " https://X.com/i/status/665052190608723968 ",
            "https://x.com/starwars/status/665052190608723968/video/1",
            "https://x.com/starwars/status/665052190608723968/photo/1?s=46",
        ] {
            assert_eq!(canonical_url(url).as_deref(), Some(CANONICAL), "{url}");
        }
    }

    #[test]
    fn canonical_url_keeps_the_selected_video_not_the_photo() {
        assert_eq!(
            canonical_url(&format!("{CANONICAL}/video/3?s=20")),
            Some(format!("{CANONICAL}/video/3"))
        );
        assert_eq!(canonical_url(&format!("{CANONICAL}/photo/3?s=20")), Some(CANONICAL.to_string()));
    }

    #[test]
    fn canonical_url_rejects_other_links() {
        for url in [
            "https://x.com/starwars",
            "https://x.com/i/spaces/1ypKdqYqLnqGW",
            "https://x.com/starwars/status/abc",
            "https://x.com/starwars/status/1/analytics",
            "https://netflix.com/a/status/1",
            "https://x.com.evil.com/a/status/1",
            "https://evil.com/?u=https://x.com/a/status/1",
        ] {
            assert_eq!(canonical_url(url), None, "{url}");
        }
    }

    #[test]
    fn is_twitter_url_checks_the_host() {
        assert!(is_twitter_url("https://x.com/starwars"));
        assert!(is_twitter_url("https://twitter.com"));
        assert!(!is_twitter_url("https://netflix.com/title/1"));
        assert!(!is_twitter_url("x.com"));
    }

    fn fmt(id: &str, size: Option<(f64, f64)>, tbr: f64, vcodec: Option<&str>) -> YtDlpFormat {
        YtDlpFormat {
            format_id: Some(id.to_string()),
            width: size.map(|s| s.0),
            height: size.map(|s| s.1),
            fps: None,
            tbr: Some(tbr),
            vcodec: vcodec.map(String::from),
            acodec: None,
            format_note: None,
            url: None,
        }
    }

    #[test]
    fn parse_formats_one_per_resolution_prefers_mp4() {
        let result = parse_formats(&[
            fmt("hls-audio-128000-Audio", None, 128.0, Some("none")),
            fmt("http-288", Some((480.0, 270.0)), 288.0, None),
            fmt("http-2176", Some((720.0, 1280.0)), 2176.0, None),
            fmt("hls-3000", Some((720.0, 1280.0)), 3000.0, Some("avc1")),
            fmt("hls-9000", Some((1920.0, 1080.0)), 9000.0, Some("avc1")),
        ]);
        let got: Vec<_> = result
            .iter()
            .map(|f| (f.quality_label.as_deref().unwrap(), f.format_id.as_deref().unwrap()))
            .collect();
        assert_eq!(got, [("1080p", "hls-9000"), ("720p", "http-2176"), ("270p", "http-288")]);
    }

    #[test]
    fn gifs_are_kept_and_recognised() {
        let mut gif = fmt("http", None, 0.0, None);
        assert_eq!(parse_formats(&[fmt("http", None, 0.0, None)])[0].quality_label.as_deref(), Some("Original"));
        assert!(!is_gif(&[fmt("http-832", None, 832.0, None)]));
        gif.url = Some("https://video.twimg.com/tweet_video/abc.mp4".to_string());
        assert!(is_gif(&[gif]));
        assert!(!is_gif(&[]));
    }

    #[test]
    fn format_selector_adds_audio_to_hls_only() {
        assert_eq!(format_selector("http-2176"), "http-2176");
        assert_eq!(format_selector("hls-1523"), "hls-1523+bestaudio/hls-1523");
        assert_eq!(format_selector("best"), "bestvideo*+bestaudio/best");
    }
}
