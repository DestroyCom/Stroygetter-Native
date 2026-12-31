import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { downloadInstagram } from "@/lib/commands";

const { invoke, captureException } = vi.hoisted(() => ({ invoke: vi.fn(), captureException: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@sentry/react", () => ({ captureException }));

describe("GlitchTip reports", () => {
  beforeEach(() => {
    vi.stubEnv("VITE_GLITCHTIP_DSN", "https://key@example.com/1");
    captureException.mockReset();
  });
  afterEach(() => vi.unstubAllEnvs());

  const fail = async (error: string) => {
    invoke.mockRejectedValue(error);
    await expect(downloadInstagram("https://www.instagram.com/p/abc/", 1, "video", "t", "a")).rejects.toBe(error);
  };

  it("sends unexpected Instagram failures", async () => {
    await fail("ffmpeg crashed");
    expect(captureException).toHaveBeenCalledWith("ffmpeg crashed", {
      extra: { command: "download_instagram", kind: "video" },
    });
  });

  it("skips the failures a user can cause", async () => {
    await fail("INSTAGRAM_LOGIN_REQUIRED");
    expect(captureException).not.toHaveBeenCalled();
  });
});
