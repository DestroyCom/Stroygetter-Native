import { beforeEach, describe, expect, it, vi } from "vitest";

const { captureException, invoke } = vi.hoisted(() => ({
  captureException: vi.fn(),
  invoke: vi.fn(),
}));
vi.mock("@sentry/react", () => ({ captureException }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@/lib/settings", () => ({
  loadDownloadSettings: () => ({ errorReportingEnabled: true }),
}));

import { fetchVideoInfo } from "@/lib/commands";

describe("error reporting", () => {
  beforeEach(() => {
    captureException.mockClear();
    vi.stubEnv("VITE_GLITCHTIP_DSN", "https://key@example.test/1");
  });

  it("tags unexpected failures with the command and source", async () => {
    invoke.mockRejectedValueOnce("ERROR: [TikTok] 1: Unable to extract data");
    await expect(fetchVideoInfo("https://vm.tiktok.com/ZM1/")).rejects.toBeTruthy();
    expect(captureException).toHaveBeenCalledWith("ERROR: [TikTok] 1: Unable to extract data", {
      tags: { command: "fetch_video_info", source: "tiktok" },
    });
  });

  it("does not report failures that are not bugs", async () => {
    invoke.mockRejectedValueOnce("ERROR: [twitch:clips] S: This clip is no longer available");
    await expect(fetchVideoInfo("https://clips.twitch.tv/S")).rejects.toBeTruthy();
    expect(captureException).not.toHaveBeenCalled();
  });

  it("reports a photo post missed because X's photo endpoint failed", async () => {
    const error = "ERROR: [twitter] 1: No video could be found in this tweet\nX photo lookup failed: HTTP 500";
    invoke.mockRejectedValueOnce(error);
    await expect(fetchVideoInfo("https://x.com/a/status/1")).rejects.toBeTruthy();
    expect(captureException).toHaveBeenCalledWith(error, {
      tags: { command: "fetch_video_info", source: "twitter" },
    });
  });
});
