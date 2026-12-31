//! SoundCloud: single tracks only, audio only.

use url::Url;

/// Error codes returned to the frontend, which translates them.
pub const ERR_NOT_TRACK: &str = "SOUNDCLOUD_NOT_TRACK";
pub const ERR_PROTECTED: &str = "SOUNDCLOUD_PROTECTED";
pub const ERR_NOT_FOUND: &str = "SOUNDCLOUD_NOT_FOUND";

/// Never pick a "preview" format: subscriber-only (Go+) tracks expose nothing but a
/// 30-second extract, which must not be saved as if it were the track.
const FORMAT: &str = "ba[format_id!*=preview]";

/// Links made by the mobile app's share sheet. yt-dlp follows their redirect.
const SHORT_HOST: &str = "on.soundcloud.com";

/// First path segments that are SoundCloud pages, not user profiles.
const RESERVED_ROOTS: &[&str] = &[
    "charts", "discover", "feed", "jobs", "pages", "player", "search", "stations", "stream",
    "tags", "upload", "you",
];

/// Second path segments that list several tracks (/user/sets/…, /user/likes…).
const PROFILE_TABS: &[&str] = &[
    "albums", "comments", "followers", "following", "likes", "popular-tracks", "reposts", "sets",
    "spotlight", "tracks",
];

fn parse(url: &str) -> Option<Url> {
    let url = Url::parse(url.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    matches!(
        url.host_str()?,
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com" | SHORT_HOST
    )
    .then_some(url)
}

/// True for any soundcloud.com page: tracks, but also playlists, profiles…
pub fn is_soundcloud_url(url: &str) -> bool {
    parse(url).is_some()
}

fn is_slug(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Returns the canonical URL of a single track (or of a short share link), without tracking
/// params, or None when the URL is not a track (playlist, profile, search…).
pub fn normalize_track_url(url: &str) -> Option<String> {
    let url = parse(url)?;
    let parts: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    if !parts.iter().all(|s| is_slug(s)) {
        return None;
    }
    if url.host_str() == Some(SHORT_HOST) {
        return (parts.len() == 1).then(|| format!("https://{SHORT_HOST}/{}", parts[0]));
    }
    let is_track = match parts.as_slice() {
        [user, track] => !RESERVED_ROOTS.contains(user) && !PROFILE_TABS.contains(track),
        // Private tracks are shared with a secret token: /user/track/s-XXXX
        [user, track, token] => {
            !RESERVED_ROOTS.contains(user)
                && !PROFILE_TABS.contains(track)
                && token.starts_with("s-")
        }
        _ => false,
    };
    is_track.then(|| format!("https://soundcloud.com/{}", parts.join("/")))
}

pub fn build_soundcloud_args() -> Vec<String> {
    ["--no-playlist", "-f", FORMAT].map(String::from).to_vec()
}

/// Replaces the yt-dlp errors we can explain with a code, and keeps the others as they are.
pub fn map_error(error: String) -> String {
    if error.contains("DRM protected") {
        ERR_PROTECTED.to_string()
    } else if error.contains("HTTP Error 404") {
        ERR_NOT_FOUND.to_string()
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_track_urls() {
        for (input, expected) in [
            ("https://soundcloud.com/a/my-track", "https://soundcloud.com/a/my-track"),
            ("https://www.soundcloud.com/a/b/", "https://soundcloud.com/a/b"),
            ("https://m.soundcloud.com/a/b?in=a/sets/c&si=1#t=0:30", "https://soundcloud.com/a/b"),
            ("https://soundcloud.com/a/b/s-AbC1", "https://soundcloud.com/a/b/s-AbC1"),
            ("https://on.soundcloud.com/AbC123?x=1", "https://on.soundcloud.com/AbC123"),
        ] {
            assert_eq!(normalize_track_url(input).as_deref(), Some(expected), "{input}");
        }
    }

    #[test]
    fn refuses_playlists_profiles_and_pages() {
        for input in [
            "https://soundcloud.com/a",
            "https://soundcloud.com/a/sets/b",
            "https://soundcloud.com/a/likes",
            "https://soundcloud.com/a/b/recommended",
            "https://soundcloud.com/search/sounds?q=x",
            "https://on.soundcloud.com/",
        ] {
            assert_eq!(normalize_track_url(input), None, "{input}");
            assert!(is_soundcloud_url(input), "{input}");
        }
    }

    #[test]
    fn ignores_other_hosts() {
        for input in [
            "https://soundcloud.com.evil.test/a/b",
            "https://evil.test/soundcloud.com/a",
            "https://www.youtube.com/watch?v=abc",
            "file://soundcloud.com/a/b",
            "soundcloud a b",
        ] {
            assert!(!is_soundcloud_url(input), "{input}");
        }
    }

    #[test]
    fn maps_known_errors() {
        assert_eq!(map_error("ERROR: This video is DRM protected".into()), ERR_PROTECTED);
        assert_eq!(map_error("ERROR: HTTP Error 404: Not Found".into()), ERR_NOT_FOUND);
        assert_eq!(map_error("ERROR: timed out".into()), "ERROR: timed out");
    }
}
