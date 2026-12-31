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

  const normalized = message?.replace(/\s+/g, " ").trim();
  if (!normalized) return fallback;
  if (normalized.length <= limit) return normalized;
  return `${normalized.slice(0, limit - 1)}…`;
}

const INSTAGRAM_ERRORS = new Map([
  ["INSTAGRAM_UNSUPPORTED", "videoSelect.errorInstagramUnsupported"],
  ["INSTAGRAM_RATE_LIMITED", "videoSelect.errorInstagramRateLimited"],
  ["INSTAGRAM_LOGIN_REQUIRED", "videoSelect.errorInstagramLoginRequired"],
]);

/** Translation key for the codes returned by `commands/instagram.rs`, null for any other error. */
export function getInstagramErrorKey(error: unknown): string | null {
  return INSTAGRAM_ERRORS.get(error instanceof Error ? error.message : String(error)) ?? null;
}
