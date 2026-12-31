import { Download, Film, Image as ImageIcon } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Progress } from "@/components/ui/progress";
import type { MediaItem, VideoInfo } from "@/lib/types";

interface Props {
  info: VideoInfo;
  onDownload: (item: MediaItem) => Promise<void>;
  isDownloading: boolean;
  progress: number;
  downloadError: string | null;
}

/** Posts that are not a single video: every photo and video, each with its own download button. */
export function PostItems({ info, onDownload, isDownloading, progress, downloadError }: Props) {
  const { t } = useTranslation();
  const [activeIndex, setActiveIndex] = useState<number | null>(null);

  return (
    <div className="@container mx-auto w-full max-w-270">
      <div className="flex flex-col gap-6 rounded-2xl border border-white/6 bg-stroy-800 p-5 sm:p-8">
        <div>
          <h2 className="mb-2 text-xl font-bold leading-snug tracking-tight line-clamp-2">{info.title}</h2>
          <p className="text-sm font-medium text-white/60">
            {info.author} · {t("videoSelect.itemCount", { count: info.items.length })}
          </p>
        </div>

        {downloadError && (
          <p role="alert" className="rounded-xl border border-red-500/30 bg-red-500/10 px-4 py-3 text-sm text-white/90">
            {downloadError}
          </p>
        )}

        <ul className="grid grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-4">
          {info.items.map((item) => {
            const isVideo = item.kind === "video";
            const Icon = isVideo ? Film : ImageIcon;
            const isActive = isDownloading && activeIndex === item.index;
            const label = t(isVideo ? "videoSelect.downloadItemVideo" : "videoSelect.downloadItemPhoto", { n: item.index });
            return (
              <li key={item.index} className="flex flex-col overflow-hidden rounded-xl border border-white/6 bg-stroy-950">
                <div className="relative flex aspect-square items-center justify-center bg-stroy-900">
                  {item.preview ? (
                    <img src={item.preview} alt="" className="absolute inset-0 size-full object-contain" />
                  ) : (
                    <Icon size={36} className="text-stroy-400" />
                  )}
                  <span className="absolute left-2 top-2 flex items-center gap-1.5 rounded bg-black/70 px-2 py-1 font-mono text-xs">
                    <Icon size={12} />
                    {item.index}
                  </span>
                </div>
                {isActive && isVideo ? (
                  <div className="flex h-11 items-center gap-2 px-3">
                    <Progress value={progress} className="h-2 flex-1" />
                    <span className="font-mono text-xs text-white/55">{Math.round(progress)}%</span>
                  </div>
                ) : (
                  <button
                    type="button"
                    disabled={isDownloading}
                    onClick={() => {
                      setActiveIndex(item.index);
                      void onDownload(item);
                    }}
                    className="flex h-11 items-center justify-center gap-2 px-2 text-[13px] font-bold text-white transition-colors hover:bg-stroy-500 focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-300 disabled:opacity-50"
                  >
                    <Download size={15} className="shrink-0" />
                    {label}
                  </button>
                )}
              </li>
            );
          })}
        </ul>

        <p className="text-center text-xs italic text-white/50">{t("videoSelect.disclaimer")}</p>
      </div>
    </div>
  );
}
