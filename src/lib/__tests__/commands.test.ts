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

import { downloadAudio, fetchVideoInfo } from "@/lib/commands";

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

  it("tags audio extraction failures with their source", async () => {
    invoke.mockRejectedValueOnce("ffmpeg failed");
    await expect(downloadAudio("https://soundcloud.com/a/b", "t", "a")).rejects.toBeTruthy();
    expect(captureException).toHaveBeenCalledWith("ffmpeg failed", {
      tags: { command: "download_audio", source: "soundcloud" },
    });
  });

  it("does not report SoundCloud refusals", async () => {
    invoke.mockRejectedValueOnce("SOUNDCLOUD_PROTECTED");
    await expect(fetchVideoInfo("https://soundcloud.com/a/b")).rejects.toBeTruthy();
    expect(captureException).not.toHaveBeenCalled();
  });

  it("does not report failures that are not bugs", async () => {
    invoke.mockRejectedValueOnce("ERROR: [twitch:clips] S: This clip is no longer available");
    await expect(fetchVideoInfo("https://clips.twitch.tv/S")).rejects.toBeTruthy();
    expect(captureException).not.toHaveBeenCalled();
  });
});
