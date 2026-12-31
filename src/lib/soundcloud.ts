/**
 * Refusals returned by the Rust backend (src-tauri/src/soundcloud.rs), with their translation.
 * They are expected answers (playlist link, subscriber-only track…), not crashes.
 */
const SOUNDCLOUD_ERRORS = new Map([
  ["SOUNDCLOUD_NOT_TRACK", "videoSelect.errorSoundcloudNotTrack"],
  ["SOUNDCLOUD_PROTECTED", "videoSelect.errorSoundcloudProtected"],
  ["SOUNDCLOUD_NOT_FOUND", "videoSelect.errorSoundcloudNotFound"],
]);

const errorCode = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Translation key of a SoundCloud refusal, or undefined for any other error. */
export function soundcloudErrorKey(error: unknown): string | undefined {
  return SOUNDCLOUD_ERRORS.get(errorCode(error));
}

/** Code for analytics, never the raw message: it can hold private links and local paths. */
export function soundcloudErrorReason(error: unknown): string {
  return soundcloudErrorKey(error) ? errorCode(error) : "UNKNOWN";
}

export function isSoundcloudUrl(url: string): boolean {
  try {
    const { hostname } = new URL(url.trim());
    return hostname === "soundcloud.com" || hostname.endsWith(".soundcloud.com");
  } catch {
    return false;
  }
}
