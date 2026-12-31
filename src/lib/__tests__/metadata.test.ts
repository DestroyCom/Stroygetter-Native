import {
  resolveLibraryReadyMetadata,
  resolveSoundcloudMetadata,
  searchItunesCover,
  splitSoundcloudTitle,
} from "../metadata";

// Mock fetch so LRClib network call fails silently (as per implementation)
// without hanging the test runner in jsdom.
globalThis.fetch = async () => new Response(null, { status: 404 });

describe("resolveLibraryReadyMetadata", () => {
  it("returns a TrackMetadata object with required fields", async () => {
    const result = await resolveLibraryReadyMetadata("Test Song", "dQw4w9WgXcQ");
    expect(result).toHaveProperty("title");
    expect(result).toHaveProperty("artist");
    expect(result).toHaveProperty("album");
    expect(result).toHaveProperty("year");
    expect(result).toHaveProperty("coverUrl");
    expect(result).toHaveProperty("lyricsLrc");
    expect(typeof result.lyricsLrc).toBe("string");
  });
});

describe("searchItunesCover", () => {
  beforeEach(() => {
    vi.stubGlobal("fetch", vi.fn());
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("returns mapped results on success", async () => {
    (fetch as ReturnType<typeof vi.fn>).mockResolvedValueOnce({
      ok: true,
      json: async () => ({
        results: [
          {
            trackName: "Song A",
            artistName: "Artist A",
            collectionName: "Album A",
            artworkUrl100: "https://example.com/100x100bb",
          },
        ],
      }),
    });

    const results = await searchItunesCover("Artist A Song A");
    expect(results).toHaveLength(1);
    expect(results[0].artworkUrl).toBe("https://example.com/1000x1000bb");
    expect(results[0].trackName).toBe("Song A");
  });

  it("returns [] on fetch error", async () => {
    (fetch as ReturnType<typeof vi.fn>).mockRejectedValueOnce(new Error("network"));
    const results = await searchItunesCover("anything");
    expect(results).toEqual([]);
  });
});

describe("splitSoundcloudTitle", () => {
  it("splits 'Artist - Title' and keeps the version suffix", () => {
    expect(splitSoundcloudTitle("A - B (Live Edit)", "Label")).toEqual({ artist: "A", title: "B (Live Edit)" });
  });

  it("prefers the publisher artist, then the title, then the uploader", () => {
    expect(splitSoundcloudTitle("80m - Song", "Label", "80M")).toEqual({ artist: "80M", title: "Song" });
    expect(splitSoundcloudTitle("Suite - Part 2", "Label", "80M")).toEqual({ artist: "80M", title: "Suite - Part 2" });
    expect(splitSoundcloudTitle("Lo-fi beat", "Me")).toEqual({ artist: "Me", title: "Lo-fi beat" });
  });
});

describe("resolveSoundcloudMetadata", () => {
  const info = {
    title: "Artist - Song (Remix)",
    author: "Label",
    thumbnail: "https://i1.sndcdn.com/x-t500x500.jpg",
    song: { year: "2024", coverUrl: "https://i1.sndcdn.com/x-original.png" },
  };
  const itunes = (trackName: string) =>
    vi.fn(async (url: string) =>
      url.includes("itunes")
        ? new Response(JSON.stringify({ results: [{ trackName, artistName: "artist", collectionName: "Album" }] }))
        : new Response(null, { status: 404 })
    );

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("keeps SoundCloud's tags and does not borrow the original song's album", async () => {
    vi.stubGlobal("fetch", itunes("Song"));
    expect(await resolveSoundcloudMetadata(info)).toMatchObject({
      artist: "Artist",
      title: "Song (Remix)",
      album: "",
      year: "2024",
      coverUrl: "https://i1.sndcdn.com/x-original.png",
    });
  });

  it("adds the album on an exact match", async () => {
    vi.stubGlobal("fetch", itunes("song (remix)"));
    expect((await resolveSoundcloudMetadata(info)).album).toBe("Album");
  });
});
