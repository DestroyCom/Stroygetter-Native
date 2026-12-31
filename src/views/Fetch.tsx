import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate, useSearchParams } from "react-router-dom";
import { toast } from "sonner";

import { GetterInput } from "@/components/custom/GetterInput";
import { PostItems } from "@/components/custom/PostItems";
import { VideoLoading } from "@/components/custom/VideoLoading";
import { VideoSelect } from "@/components/custom/VideoSelect";
import { sourceFromUrl, trackEvent } from "@/lib/analytics";
import {
	downloadAudio,
	downloadInstagram,
	downloadLibraryReady,
	downloadTiktok,
	downloadTwitch,
	downloadTwitter,
	downloadVideo,
	fetchVideoInfo,
	onDownloadProgress,
} from "@/lib/commands";
import { resolveLibraryReadyMetadata, resolveSoundcloudMetadata } from "@/lib/metadata";
import { getErrorMessage, getErrorReason, getSourceError } from "@/lib/error-message";
import type { DownloadFormat, MediaItem, VideoInfo } from "@/lib/types";

const INSTAGRAM_KIND = {
	"instagram-video": "video",
	"instagram-audio": "audio",
	"instagram-photo": "photo",
} as const;

export function Fetch() {
	const [searchParams] = useSearchParams();
	const navigate = useNavigate();
	const { t } = useTranslation();
	const url = searchParams.get("url") ?? "";

	const [info, setInfo] = useState<VideoInfo | null>(null);
	const [isLoading, setIsLoading] = useState(false);
	const [fetchElapsed, setFetchElapsed] = useState(0);
	const [fetchError, setFetchError] = useState<string | null>(null);
	const [isDownloading, setIsDownloading] = useState(false);
	const [progress, setProgress] = useState(0);
	const [downloadError, setDownloadError] = useState<string | null>(null);

	useEffect(() => {
		if (!url) {
			navigate("/");
			return;
		}
		setIsLoading(true);
		setFetchError(null);
		setInfo(null);
		setFetchElapsed(0);

		const timer = setInterval(() => setFetchElapsed((s) => s + 1), 1000);

		fetchVideoInfo(url)
			.then(setInfo)
			.catch((e: unknown) => {
				trackEvent("error_displayed", {
					type: "video_load_error",
					source: sourceFromUrl(url),
					message: getErrorReason(e),
				});
				const known = getSourceError(e);
				setFetchError(
					known
						? t(known.key, { source: known.source })
						: getErrorMessage(e, t("videoSelect.errorFetch")),
				);
			})
			.finally(() => {
				setIsLoading(false);
				clearInterval(timer);
			});

		return () => clearInterval(timer);
	}, [url, navigate, t]);

	useEffect(() => {
		let unlisten: (() => void) | null = null;
		let mounted = true;
		onDownloadProgress((payload) => setProgress(payload.percent)).then((fn) => {
			if (mounted) {
				unlisten = fn;
			} else {
				fn();
			}
		});
		return () => {
			mounted = false;
			unlisten?.();
		};
	}, []);

	const handleDownload = async (
		fmt: DownloadFormat,
		quality: string,
		item?: MediaItem,
	) => {
		if (!info) return;
		setDownloadError(null);
		setIsDownloading(true);
		setProgress(0);

		const source = info.source;
		const format: "video" | "audio" | "photo" | "library_ready" =
			fmt === "mp3" ||
			fmt === "wav" ||
			fmt === "tiktok-audio" ||
			fmt === "twitch-audio" ||
			fmt === "twitter-audio" ||
			fmt === "instagram-audio"
				? "audio"
				: fmt === "library-ready"
					? "library_ready"
					: fmt === "instagram-photo"
						? "photo"
						: "video";

		trackEvent("download_started", { source, format });
		const downloadStartTime = Date.now();

		try {
			if (fmt === "mp4") {
				await downloadVideo(
					url,
					quality,
					info.title,
					info.author,
					info.thumbnail,
				);
			} else if (fmt === "mp3") {
				await downloadAudio(url, info.title, info.author, info.thumbnail);
			} else if (fmt === "wav") {
				await downloadAudio(url, info.title, info.author, info.thumbnail, "wav");
			} else if (fmt === "tiktok-no-watermark") {
				await downloadTiktok(
					url,
					false,
					false,
					info.title,
					info.author,
					info.thumbnail,
				);
			} else if (fmt === "tiktok-watermark") {
				await downloadTiktok(
					url,
					true,
					false,
					info.title,
					info.author,
					info.thumbnail,
				);
			} else if (fmt === "tiktok-audio") {
				await downloadTiktok(
					url,
					false,
					true,
					info.title,
					info.author,
					info.thumbnail,
				);
			} else if (fmt === "twitch-video") {
				await downloadTwitch(
					url,
					quality,
					info.title,
					info.author,
					info.thumbnail,
				);
			} else if (fmt === "twitch-audio") {
				await downloadTwitch(
					url,
					"audio",
					info.title,
					info.author,
					info.thumbnail,
				);
			} else if (
				fmt === "instagram-video" ||
				fmt === "instagram-audio" ||
				fmt === "instagram-photo"
			) {
				const target = item ?? info.items[0];
				await downloadInstagram(
					target.url ?? url,
					target.index,
					INSTAGRAM_KIND[fmt],
					info.title,
					info.author,
					target.imageUrl,
				);
			} else if (fmt === "twitter-video" || fmt === "twitter-audio") {
				await downloadTwitter(
					url,
					fmt === "twitter-audio" ? "audio" : quality,
					info.title,
					info.author,
					info.thumbnail,
				);
			} else if (fmt === "library-ready") {
				const videoId =
					url.match(/[?&]v=([^&]+)/)?.[1] ??
					url.match(/youtu\.be\/([A-Za-z0-9_-]{11})/)?.[1] ??
					"";
				const meta =
					source === "soundcloud"
						? await resolveSoundcloudMetadata(info)
						: await resolveLibraryReadyMetadata(info.title, videoId);
				await downloadLibraryReady({
					url,
					title: meta.title,
					artist: meta.artist,
					album: meta.album,
					year: meta.year,
					coverUrl: meta.coverUrl,
					coverUrlFallback: meta.coverUrlFallback,
					lyricsLrc: meta.lyricsLrc,
					thumbnail: info.thumbnail,
				});
			} else {
				throw new Error(`Unhandled download format: ${fmt}`);
			}
			trackEvent("download_completed", {
				source,
				format,
				duration_ms: Date.now() - downloadStartTime,
			});
			window.dispatchEvent(new Event("download-complete"));
			toast.success(t("toast.downloadComplete", "Téléchargement terminé"));
		} catch (e: unknown) {
			const known = getSourceError(e);
			const errorMsg = known
				? t(known.key, { source: known.source })
				: getErrorMessage(e, t("videoSelect.errorDownload"));
			trackEvent("download_failed", { source, format, reason: getErrorReason(e) });
			setDownloadError(errorMsg);
		} finally {
			setIsDownloading(false);
		}
	};

	// A lone video gets the usual format picker, anything else one button per item
	const isPost =
		info?.source === "instagram" &&
		(info.items.length > 1 || info.items[0]?.kind === "photo");

	return (
		<div className="flex flex-col gap-6 px-6 py-8">
			<GetterInput initialUrl={url} />
			{isLoading && <VideoLoading elapsed={fetchElapsed} />}
			{fetchError && (
				<div className="mx-auto flex min-h-48 w-full max-w-5xl items-center justify-center rounded-2xl border-2 border-dashed border-stroy-800">
					<p className="text-center font-bold text-white">{fetchError}</p>
				</div>
			)}
			{info && isPost && (
				<PostItems
					info={info}
					onDownload={(item) =>
						handleDownload(
							item.kind === "photo" ? "instagram-photo" : "instagram-video",
							"",
							item,
						)
					}
					isDownloading={isDownloading}
					progress={progress}
					downloadError={downloadError}
				/>
			)}
			{info && !isPost && (
				<VideoSelect
					info={info}
					onDownload={handleDownload}
					isDownloading={isDownloading}
					progress={progress}
					downloadError={downloadError}
				/>
			)}
		</div>
	);
}
