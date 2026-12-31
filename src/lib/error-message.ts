/**
 * Tauri rejects failed `invoke` calls with a string, while browser APIs and
 * application code commonly reject with Error objects. Normalize both forms
 * before displaying an error so native failures are not hidden by a generic
 * fallback message.
 */
export function getErrorMessage(error: unknown, fallback: string, maxLength = 280): string {
  const limit = Number.isFinite(maxLength) ? Math.max(1, Math.floor(maxLength)) : 280;
  let message: string | null = null;

  if (error instanceof Error) {
    message = error.message;
  } else if (typeof error === "string") {
    message = error;
  } else if (typeof error === "object" && error !== null && "message" in error) {
    const candidate = error.message;
    if (typeof candidate === "string") {
      message = candidate;
    }
  }

  // yt-dlp prints its warnings first: without this, truncation could drop the actual error
  const errorStart = message?.search(/^ERROR: /m) ?? -1;
  if (message && errorStart > 0) message = message.slice(errorStart);

  const normalized = message?.replace(/\s+/g, " ").trim();
  if (!normalized) return fallback;
  if (normalized.length <= limit) return normalized;
  return `${normalized.slice(0, limit - 1)}…`;
}

const SOURCE_ERRORS: Array<[RegExp, string]> = [
  // SoundCloud: codes from src-tauri/src/soundcloud.rs, or yt-dlp's own words during a download
  [/SOUNDCLOUD_NOT_TRACK/, "videoSelect.errorSoundcloudNotTrack"],
  [/SOUNDCLOUD_PROTECTED|\[soundcloud\].*DRM protected/i, "videoSelect.errorSoundcloudProtected"],
  [/SOUNDCLOUD_NOT_FOUND|\[soundcloud\].*HTTP Error 404/i, "videoSelect.errorSoundcloudNotFound"],
  // Instagram: codes from src-tauri/src/commands/instagram.rs
  [/INSTAGRAM_UNSUPPORTED/, "videoSelect.errorInstagramUnsupported"],
  [/INSTAGRAM_RATE_LIMITED/, "videoSelect.errorInstagramRateLimited"],
  [/INSTAGRAM_STORY_NEEDS_COOKIES/, "videoSelect.errorInstagramStoryNeedsCookies"],
  [/INSTAGRAM_STORY_UNAVAILABLE/, "videoSelect.errorInstagramStoryUnavailable"],
  [/INSTAGRAM_LOGIN_REQUIRED/, "videoSelect.errorInstagramLoginRequired"],
  // yt-dlp words TikTok's status 10204 this way, but TikTok also sends it for deleted posts
  [/IP address is blocked/i, "videoSelect.errorMediaMissingOrBlocked"],
  [/HTTP Error 429|Too Many Requests/i, "videoSelect.errorSourceBlocked"],
  [
    /do not have permission to view|requiring login|Log in(to| for) |logged into an account|does not have access to this subscriber-only|only available for registered users|requires authentication|not authorized to view|age-restricted/i,
    "videoSelect.errorMediaPrivate",
  ],
  // "status code 0" means the page could not be read, not that the post is gone
  [
    /no longer available|Unsupported URL|Video \S+ does not exist|Video not available, status code (?!0\b)\d+|HTTP Error 404/i,
    "videoSelect.errorMediaUnavailable",
  ],
  // X (Twitter)
  [/\[twitter\].*(API says|tweet is unavailable|#\d+ is unavailable|suspended)/i, "videoSelect.errorMediaUnavailable"],
  [/No video could be found|is not a video|No suitable extractor|TWITTER_NO_VIDEO/i, "videoSelect.errorTwitterNoVideo"],
  [/TWITTER_UNSUPPORTED_URL/, "videoSelect.errorTwitterUnsupportedUrl"],
];

// The X one covers our own codes, and "No suitable extractor": yt-dlp is only restricted
// to one extractor for X posts, where it means that the post just links to another site.
const SOURCES: Array<[RegExp, string]> = [
  [/ERROR: \[[\w.:]*tiktok/i, "TikTok"],
  // TikTok sends dead share links to its home page, which yt-dlp can't download
  [/ERROR: Unsupported URL: https:\/\/www\.tiktok\.com\/(\?|\s*$)/, "TikTok"],
  [/ERROR: \[[\w.:]*twitch/i, "Twitch"],
  [/ERROR: \[twitter|ERROR: No suitable extractor|^TWITTER_/, "X"],
  [/ERROR: \[soundcloud|^SOUNDCLOUD_/, "SoundCloud"],
  [/^INSTAGRAM_/, "Instagram"],
];

/**
 * Translation key for the TikTok / Twitch / X / SoundCloud / Instagram failures a user can act on, read from yt-dlp's
 * ERROR lines. Null for anything else, YouTube included: the raw message is shown.
 */
export function getSourceError(error: unknown): { key: string; source: string } | null {
  const text = error instanceof Error ? error.message : String(error);
  for (const line of text.split("\n")) {
    const source = SOURCES.find(([pattern]) => pattern.test(line))?.[1];
    if (!source) continue;
    const key = SOURCE_ERRORS.find(([pattern]) => pattern.test(line))?.[1];
    return key ? { key, source } : null;
  }
  return null;
}

/**
 * Short code for analytics, never the raw message: it can hold post IDs and local paths.
 * `videoSelect.errorMediaPrivate` gives `MEDIA_PRIVATE`, the code the website reports.
 */
export function getErrorReason(error: unknown): string {
  const key = getSourceError(error)?.key;
  if (!key) return "UNKNOWN";
  return key
    .replace(/^videoSelect\.error/, "")
    .replace(/\B[A-Z]/g, "_$&")
    .toUpperCase();
}
