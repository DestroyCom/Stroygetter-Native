//! X (Twitter) support: URL parsing, yt-dlp arguments and format list.
//!
//! Works without an X account: X serves public posts to logged-out visitors, but hides
//! protected accounts and most age-restricted posts. Those need the browser cookies setting.

use crate::commands::info::{FormatEntry, YtDlpFormat};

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
/// `/video/N` selects the Nth media of the post and is kept. `/video/1` and `/photo/1` are
/// dropped: they are the default anyway, and yt-dlp rejects them on GIF posts.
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
        ["video" | "photo", index] => match index.parse::<u8>().ok()? {
            0 | 1 => Some(base),
            n => Some(format!("{base}/video/{n}")),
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

/// yt-dlp numbers the videos of a post that holds several ("My post #2").
pub fn strip_video_number(title: &str) -> &str {
    match title.rsplit_once(" #") {
        Some((rest, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => title,
    }
}

/// yt-dlp `-f` value. HLS video streams have no sound, so the audio stream is added.
pub fn format_selector(format_id: &str) -> String {
    if is_hls(format_id) {
        format!("{format_id}+bestaudio/{format_id}")
    } else {
        format_id.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn canonical_url_keeps_selected_media() {
        assert_eq!(
            canonical_url(&format!("{CANONICAL}/photo/3?s=20")),
            Some(format!("{CANONICAL}/video/3"))
        );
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
    fn strip_video_number_only_removes_a_trailing_number() {
        assert_eq!(strip_video_number("Demo - Post #2"), "Demo - Post");
        assert_eq!(strip_video_number("Demo - Post #tag"), "Demo - Post #tag");
        assert_eq!(strip_video_number("Demo - Post"), "Demo - Post");
    }

    #[test]
    fn format_selector_adds_audio_to_hls_only() {
        assert_eq!(format_selector("http-2176"), "http-2176");
        assert_eq!(format_selector("hls-1523"), "hls-1523+bestaudio/hls-1523");
    }
}
