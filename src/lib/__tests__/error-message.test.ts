import { describe, expect, it } from "vitest";
import { getErrorMessage, getErrorReason, getSourceError } from "@/lib/error-message";

describe("getErrorMessage", () => {
  it("preserves Tauri string errors", () => {
    expect(getErrorMessage("ffmpeg exited with error: dyld", "Download failed")).toBe(
      "ffmpeg exited with error: dyld",
    );
  });

  it("preserves Error messages", () => {
    expect(getErrorMessage(new Error("network unavailable"), "Download failed")).toBe(
      "network unavailable",
    );
  });

  it("normalizes multiline errors and applies a display limit", () => {
    expect(getErrorMessage("line one\nline two", "Download failed")).toBe("line one line two");
    expect(getErrorMessage("123456", "Download failed", 5)).toBe("1234…");
  });

  it("keeps the error when long warnings come first", () => {
    const raw = `process exited with error: WARNING: ${"x".repeat(400)}\nERROR: [youtube] a: Video unavailable\n`;
    expect(getErrorMessage(raw, "Download failed")).toBe("ERROR: [youtube] a: Video unavailable");
  });

  it("uses the fallback for empty or unknown errors", () => {
    expect(getErrorMessage("  ", "Download failed")).toBe("Download failed");
    expect(getErrorMessage({ reason: "unknown" }, "Download failed")).toBe("Download failed");
  });

  it("clamps invalid display limits", () => {
    expect(getErrorMessage("abcdef", "Download failed", 0)).toBe("…");
    expect(getErrorMessage("abcdef", "Download failed", -10)).toBe("…");
    expect(getErrorMessage("abcdef", "Download failed", Number.NaN)).toBe("abcdef");
  });
});

describe("getSourceError", () => {
  const tauri = (line: string) => `process exited with error: WARNING: noise\n${line}\n`;

  it.each([
    ["ERROR: [TikTok] 1: Your IP address is blocked from accessing this post", "errorMediaMissingOrBlocked", "TikTok"],
    ["ERROR: [TikTok] 1: HTTP Error 429: Too Many Requests", "errorSourceBlocked", "TikTok"],
    ["ERROR: Unsupported URL: https://www.tiktok.com/?_r=1", "errorMediaUnavailable", "TikTok"],
    ["ERROR: [TikTok] 1: You do not have permission to view this post. Log into an account", "errorMediaPrivate", "TikTok"],
    ["ERROR: [vm.tiktok] 1: HTTP Error 404: Not Found", "errorMediaUnavailable", "TikTok"],
    ["ERROR: [twitch:clips] Slug: This clip is no longer available", "errorMediaUnavailable", "Twitch"],
    ["ERROR: [twitter] 1: NSFW tweet requires authentication. Use --cookies", "errorMediaPrivate", "X"],
    ["ERROR: [twitter] 1: Twitter API says: Age-restricted adult content", "errorMediaPrivate", "X"],
    ["ERROR: [soundcloud] 1: This video is DRM protected", "errorSoundcloudProtected", "SoundCloud"],
    ["ERROR: [soundcloud] a/b: Unable to download JSON metadata: HTTP Error 404: Not Found", "errorSoundcloudNotFound", "SoundCloud"],
    ["ERROR: [twitter] 1: Requested tweet is unavailable", "errorMediaUnavailable", "X"],
    ["ERROR: [twitter] 1: No video could be found in this tweet", "errorTwitterNoVideo", "X"],
    ["ERROR: No suitable extractor found for URL https://example.com", "errorTwitterNoVideo", "X"],
    ["ERROR: [twitch:vod] v1: Video v1 does not exist", "errorMediaUnavailable", "Twitch"],
    ["ERROR: [twitch:vod] v1: You must be logged into an account that has access to this subscriber-only content", "errorMediaPrivate", "Twitch"],
    ["ERROR: [twitch:vod] v1: Your account does not have access to this subscriber-only content", "errorMediaPrivate", "Twitch"],
  ])("%s", (line, key, source) => {
    expect(getSourceError(tauri(line))).toEqual({ key: `videoSelect.${key}`, source });
  });

  it("reads the codes returned by the Rust side", () => {
    expect(getSourceError("TWITTER_NO_VIDEO")?.key).toBe("videoSelect.errorTwitterNoVideo");
    expect(getSourceError("TWITTER_UNSUPPORTED_URL")?.key).toBe("videoSelect.errorTwitterUnsupportedUrl");
  });

  it.each([
    ["SOUNDCLOUD_NOT_TRACK", "errorSoundcloudNotTrack"],
    ["SOUNDCLOUD_PROTECTED", "errorSoundcloudProtected"],
    ["SOUNDCLOUD_NOT_FOUND", "errorSoundcloudNotFound"],
  ])("reads %s and reports it under the same code", (code, key) => {
    expect(getSourceError(code)).toEqual({ key: `videoSelect.${key}`, source: "SoundCloud" });
    expect(getErrorReason(code)).toBe(code);
  });

  it.each([
    ["INSTAGRAM_UNSUPPORTED", "errorInstagramUnsupported"],
    ["INSTAGRAM_RATE_LIMITED", "errorInstagramRateLimited"],
    ["INSTAGRAM_STORY_NEEDS_COOKIES", "errorInstagramStoryNeedsCookies"],
    ["INSTAGRAM_STORY_UNAVAILABLE", "errorInstagramStoryUnavailable"],
    ["INSTAGRAM_LOGIN_REQUIRED", "errorInstagramLoginRequired"],
  ])("reads %s and reports it under the same code", (code, key) => {
    expect(getSourceError(code)).toEqual({ key: `videoSelect.${key}`, source: "Instagram" });
    expect(getErrorReason(code)).toBe(code);
  });

  it("ignores YouTube and unknown failures", () => {
    expect(getSourceError(tauri("ERROR: [youtube] x: HTTP Error 429"))).toBeNull();
    expect(getSourceError(tauri("ERROR: [TikTok] 1: Video not available, status code 0"))).toBeNull();
    expect(getSourceError("ffmpeg not found")).toBeNull();
  });
});

it("getErrorReason gives the website's codes, and never the raw message", () => {
  expect(getErrorReason("ERROR: [TikTok] 1: You do not have permission to view this post")).toBe("MEDIA_PRIVATE");
  expect(getErrorReason("ERROR: [twitch:clips] S: This clip is no longer available")).toBe("MEDIA_UNAVAILABLE");
  expect(getErrorReason("ERROR: [TikTok] 1: HTTP Error 429")).toBe("SOURCE_BLOCKED");
  expect(getErrorReason("ERROR: [youtube] x: /home/me/video.mp4")).toBe("UNKNOWN");
});
