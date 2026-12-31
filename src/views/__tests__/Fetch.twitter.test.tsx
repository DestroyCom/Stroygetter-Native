import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MediaItem } from "@/lib/types";
import { Fetch } from "../Fetch";

const { invoke, trackEvent } = vi.hoisted(() => ({ invoke: vi.fn(), trackEvent: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@/lib/analytics", async (original) => ({ ...(await original<object>()), trackEvent }));
vi.mock("react-i18next", () => {
  const t = (key: string, opts?: { n?: number }) => (opts?.n ? `${key} ${opts.n}` : key);
  return { useTranslation: () => ({ t }), initReactI18next: { type: "3rdParty", init: () => {} } };
});

const URL = "https://x.com/demo/status/1";
const ITEMS: MediaItem[] = [
  { index: 1, kind: "photo", fileUrl: "https://pbs.twimg.com/media/A.jpg" },
  { index: 2, kind: "video", videoUrl: "https://x.com/i/status/1/video/2" },
  { index: 3, kind: "video", fileUrl: "https://video.twimg.com/tweet_video/G.mp4" },
];

const argsOf = (command: string) => invoke.mock.calls.find(([name]) => name === command)?.[1];

describe("Fetch, X posts with photos", () => {
  beforeEach(() => {
    cleanup();
    trackEvent.mockReset();
    invoke.mockReset();
    invoke.mockImplementation(async (command: string) =>
      command === "fetch_video_info"
        ? { title: "Hello", author: "Demo", source: "twitter", formats: [], hasAudio: false, items: ITEMS }
        : "/tmp/f",
    );
    render(
      <MemoryRouter initialEntries={[`/fetch?url=${encodeURIComponent(URL)}`]}>
        <Fetch />
      </MemoryRouter>,
    );
  });

  it("downloads a photo from its file and tracks it as a photo", async () => {
    fireEvent.click(await screen.findByText("videoSelect.downloadItemPhoto 1"));
    await waitFor(() => expect(argsOf("download_twitter_media")).toMatchObject({ url: URL, fileUrl: ITEMS[0].fileUrl }));
    await waitFor(() =>
      expect(trackEvent).toHaveBeenCalledWith(
        "download_completed",
        expect.objectContaining({ source: "twitter", format: "photo" }),
      ),
    );
  });

  it("downloads a video of the post through yt-dlp, in the best quality", async () => {
    fireEvent.click(await screen.findByText("videoSelect.downloadItemVideo 2"));
    await waitFor(() =>
      expect(argsOf("download_twitter")).toMatchObject({ url: ITEMS[1].videoUrl, formatId: "best" }),
    );
  });

  it("downloads a GIF from its file", async () => {
    fireEvent.click(await screen.findByText("videoSelect.downloadItemVideo 3"));
    await waitFor(() => expect(argsOf("download_twitter_media")).toMatchObject({ fileUrl: ITEMS[2].fileUrl }));
    expect(trackEvent).toHaveBeenCalledWith("download_started", { source: "twitter", format: "video" });
  });
});
