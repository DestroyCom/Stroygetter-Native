export interface FormatEntry {
  itag?: string;
  formatId?: string;
  qualityLabel?: string;
}

/** One photo or video of a post that holds several. */
export interface MediaItem {
  /** 1-based position in the post. */
  index: number;
  kind: "photo" | "video";
  preview?: string | null;
  /** Photos and GIFs: the file itself. */
  fileUrl?: string | null;
  /** Videos: link to download. */
  videoUrl?: string | null;
}

export interface VideoInfo {
  title: string;
  author: string;
  thumbnail?: string;
  duration?: number;
  source: "youtube" | "tiktok" | "twitch" | "twitter" | "unknown";
  formats: FormatEntry[];
  /** false = silent source (GIFs on X) */
  hasAudio: boolean;
  /** Posts with photos (X only). Empty = single video, described by `formats`. */
  items: MediaItem[];
}

export interface DownloadRecord {
  id: string;
  url: string;
  title: string;
  author?: string;
  thumbnailUrl?: string;
  format: string;
  filePath: string;
  createdAt: number;
}

export type DownloadFormat =
  | "mp4"
  | "mp3"
  | "wav"
  | "library-ready"
  | "tiktok-no-watermark"
  | "tiktok-watermark"
  | "tiktok-audio"
  | "twitch-video"
  | "twitch-audio"
  | "twitter-video"
  | "twitter-audio"
  | "twitter-photo";

export interface DownloadProgress {
  phase: "downloading" | "fetching_cover" | "embedding";
  percent: number;
}

export interface AudioMetadata {
  title?: string;
  artist?: string;
  album?: string;
  year?: string;
  coverBase64?: string;
  lyricsPlain?: string;
  lyricsLrc?: string;
}

export interface WriteMetadataArgs {
  path: string;
  title: string;
  artist: string;
  album: string;
  year: string;
  coverUrl?: string;
  coverPath?: string;
  lyricsPlain: string;
  lyricsLrc: string;
}

export interface ItunesCoverResult {
  trackName: string;
  artistName: string;
  collectionName: string;
  artworkUrl: string;
}
