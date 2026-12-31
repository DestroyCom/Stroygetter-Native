import { beforeEach, describe, expect, it, vi } from "vitest";

const { captureException, invoke } = vi.hoisted(() => ({
  captureException: vi.fn(),
  invoke: vi.fn(),
}));
vi.mock("@sentry/react", () => ({ captureException }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("../settings", () => ({
  loadDownloadSettings: () => ({ errorReportingEnabled: true }),
}));

import { downloadAudio, fetchVideoInfo } from "../commands";
import { isSoundcloudUrl, soundcloudErrorKey, soundcloudErrorReason } from "../soundcloud";

const TRACK = "https://soundcloud.com/artist/track";

describe("SoundCloud error reporting", () => {
  beforeEach(() => {
    captureException.mockClear();
    vi.stubEnv("VITE_GLITCHTIP_DSN", "https://key@example.com/1");
  });

  it.each(["SOUNDCLOUD_NOT_TRACK", "SOUNDCLOUD_PROTECTED", "SOUNDCLOUD_NOT_FOUND"])(
    "does not report the %s refusal, but still rejects",
    async (code) => {
      invoke.mockRejectedValueOnce(code);
      await expect(fetchVideoInfo(TRACK)).rejects.toBe(code);
      expect(captureException).not.toHaveBeenCalled();
    },
  );

  it("reports real failures with their source", async () => {
    invoke.mockRejectedValueOnce("ffmpeg failed");
    await expect(downloadAudio(TRACK, "t", "a")).rejects.toBe("ffmpeg failed");
    expect(captureException).toHaveBeenCalledWith("ffmpeg failed", {
      tags: { command: "download_audio", source: "soundcloud" },
    });
  });

  it("leaves the reports of other sources unchanged", async () => {
    invoke.mockRejectedValueOnce("boom");
    await expect(fetchVideoInfo("https://youtu.be/abc")).rejects.toBe("boom");
    expect(captureException).toHaveBeenCalledWith("boom", {
      tags: { command: "fetch_video_info" },
    });
  });
});

describe("soundcloud helpers", () => {
  it("recognizes SoundCloud hosts only", () => {
    expect(isSoundcloudUrl("https://on.soundcloud.com/AbC")).toBe(true);
    expect(isSoundcloudUrl("https://notsoundcloud.com/a/b")).toBe(false);
    expect(isSoundcloudUrl("nope")).toBe(false);
  });

  it("maps only known codes", () => {
    expect(soundcloudErrorKey("SOUNDCLOUD_PROTECTED")).toBe("videoSelect.errorSoundcloudProtected");
    expect(soundcloudErrorKey("toString")).toBeUndefined();
    expect(soundcloudErrorReason("SOUNDCLOUD_NOT_FOUND")).toBe("SOUNDCLOUD_NOT_FOUND");
    expect(soundcloudErrorReason("ERROR: /home/me/x")).toBe("UNKNOWN");
  });
});
