import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MediaItem } from "@/lib/types";
import { Fetch } from "../Fetch";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("react-i18next", () => {
  const t = (key: string, opts?: { n?: number }) => (opts?.n ? `${key} ${opts.n}` : key);
  return { useTranslation: () => ({ t }), initReactI18next: { type: "3rdParty", init: () => {} } };
});

const URL = "https://www.instagram.com/p/abc/";
const photo = (index: number): MediaItem => ({ index, kind: "photo", imageUrl: `https://x.cdninstagram.com/${index}.jpg`, hasAudio: false });
const video = (index: number, hasAudio = true): MediaItem => ({ index, kind: "video", hasAudio });

function open(result: MediaItem[] | string, download: () => Promise<string> = async () => "/tmp/f") {
  invoke.mockImplementation(async (command: string) => {
    if (command === "download_instagram") return download();
    if (command !== "fetch_video_info") return undefined;
    if (typeof result === "string") throw result;
    return { title: "Hello", author: "nasa", source: "instagram", formats: [], hasAudio: result[0]?.hasAudio ?? false, items: result };
  });
  render(
    <MemoryRouter initialEntries={[`/fetch?url=${encodeURIComponent(URL)}`]}>
      <Fetch />
    </MemoryRouter>,
  );
}

const downloadArgs = () => invoke.mock.calls.find(([command]) => command === "download_instagram")?.[1];

describe("Fetch, Instagram posts", () => {
  beforeEach(() => {
    cleanup();
    invoke.mockReset();
  });

  it("offers video and audio for a lone video", async () => {
    open([video(1)]);
    fireEvent.click(await screen.findByText("videoSelect.formatInstagramAudio"));
    fireEvent.click(screen.getByText("videoSelect.downloadButton"));
    await waitFor(() => expect(downloadArgs()).toMatchObject({ url: URL, item: 1, kind: "audio" }));
  });

  it("does not offer audio for a silent video", async () => {
    open([video(1, false)]);
    await screen.findByText("videoSelect.formatInstagramVideo");
    expect(screen.queryByText("videoSelect.formatInstagramAudio")).toBeNull();
  });

  it("downloads the chosen item of a carousel, by its position in the post", async () => {
    open([photo(1), video(3)]);
    fireEvent.click(await screen.findByText("videoSelect.downloadItemVideo 3"));
    await waitFor(() => expect(downloadArgs()).toMatchObject({ item: 3, kind: "video" }));
  });

  it("downloads a story through its own link, not the link of all the stories", async () => {
    const story = "https://www.instagram.com/stories/nasa/123/";
    open([photo(1), { ...video(2), url: story }]);
    fireEvent.click(await screen.findByText("videoSelect.downloadItemVideo 2"));
    await waitFor(() => expect(downloadArgs()).toMatchObject({ url: story, kind: "video" }));
  });

  it("downloads a photo from its image URL", async () => {
    open([photo(1)]);
    fireEvent.click(await screen.findByText("videoSelect.downloadItemPhoto 1"));
    await waitFor(() =>
      expect(downloadArgs()).toMatchObject({ item: 1, kind: "photo", imageUrl: "https://x.cdninstagram.com/1.jpg" }),
    );
  });

  it("translates the error codes of the lookup and of the download", async () => {
    open("INSTAGRAM_LOGIN_REQUIRED");
    await screen.findByText("videoSelect.errorInstagramLoginRequired");
    cleanup();
    open([photo(1), video(2)], async () => {
      throw "INSTAGRAM_RATE_LIMITED";
    });
    fireEvent.click(await screen.findByText("videoSelect.downloadItemVideo 2"));
    await screen.findByText("videoSelect.errorInstagramRateLimited");
  });
});
