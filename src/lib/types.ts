export interface FormatEntry {
  itag?: string;
  formatId?: string;
  qualityLabel?: string;
}

export interface MediaItem {
  /** 1-based position in the post. */
  index: number;
  /** Stories only: the item's own link, used to download it. */
  url?: string | null;
  kind: "photo" | "video";
  imageUrl?: string | null;
  /** data: URL */
  preview?: string | null;
  duration?: number | null;
  hasAudio: boolean;
}

/** Song details published by the source itself. */
export interface SongInfo {
  artist?: string;
  year?: string;
  coverUrl?: string;
  coverUrlFallback?: string;
}

export interface VideoInfo {
  title: string;
  author: string;
  thumbnail?: string;
  duration?: number;
  source: "youtube" | "tiktok" | "twitch" | "instagram" | "twitter" | "soundcloud" | "unknown";
  formats: FormatEntry[];
  /** false = silent source (GIFs on X) */
  hasAudio: boolean;
  /** SoundCloud only */
  song?: SongInfo;
  /** Instagram only: the photos and videos of the post. */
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
  | "instagram-video"
  | "instagram-audio"
  | "instagram-photo"
  | "twitter-video"
  | "twitter-audio";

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
