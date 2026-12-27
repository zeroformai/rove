// Formatting and status rules for the downloads panel, ported from Zigzag's
// DownloadRowView/DownloadManager presentation (Apache-2.0).
import type { DownloadItem } from "./types";
import { DEFAULT_INTERFACE_LANGUAGE, translate, type InterfaceLanguage } from "./language";

// Keep the Library and file icons in sync with native download organization.
export function downloadType(name: string) {
  if (/\.(png|jpe?g|gif|webp|svg|bmp|tiff?|ico|avif|heic)$/i.test(name)) return "image";
  if (/\.(mp4|mkv|webm|mov|avi|m4v|wmv)$/i.test(name)) return "video";
  if (/\.(mp3|wav|flac|aac|m4a|ogg|opus)$/i.test(name)) return "audio";
  if (/\.(pdf|txt|md|rtf|docx?|odt|xlsx?|ods|csv|pptx?|odp|epub)$/i.test(name)) return "document";
  if (/\.(zip|rar|7z|tar|gz|bz2|xz|tgz|zst)$/i.test(name)) return "archive";
  if (/\.(exe|msi|msix|msixbundle|appx|appxbundle|dmg|pkg|apk|deb|rpm|appimage)$/i.test(name)) return "app";
}

/** Byte sizes the way the panel writes them: compact, 1024-based, one decimal. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 10 || Number.isInteger(value) ? 0 : 1;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

export function downloadFraction(item: Pick<DownloadItem, "received" | "total">): number {
  if (!item.total || item.total <= 0) return 0;
  return Math.min(1, Math.max(0, item.received / item.total));
}

export function downloadPercent(item: Pick<DownloadItem, "received" | "total">): number {
  const percent = Math.round(downloadFraction(item) * 100);
  return item.received < item.total ? Math.min(99, percent) : percent;
}

/** All bytes arrived, but the engine may still need a scan or user decision. */
export function isFinalizingDownload(item: Pick<DownloadItem, "state" | "received" | "total">): boolean {
  return item.state === "inProgress" && item.total > 0 && item.received >= item.total;
}

/** The line under the file name, in Zigzag's plain words. */
export function downloadStatus(item: DownloadItem, language: InterfaceLanguage = DEFAULT_INTERFACE_LANGUAGE): string {
  const t = (message: string) => translate(language, message);
  switch (item.state) {
    case "inProgress":
      if (isFinalizingDownload(item)) {
        return `${t("正在等待下载结果")} · ${formatBytes(item.received)}`;
      }
      return item.total > 0
        ? `${downloadPercent(item)}% · ${formatBytes(item.received)} / ${formatBytes(item.total)}`
        : `${t("正在下载")} · ${formatBytes(item.received)}`;
    case "paused":
      return item.total > 0
        ? `${t("已暂停")} · ${downloadPercent(item)}% · ${formatBytes(item.received)} / ${formatBytes(item.total)}`
        : t("已暂停");
    case "finished":
      return item.exists === false
        ? t("文件已被移动或删除")
        : `${t("已完成")} · ${formatBytes(item.total || item.received)}`;
    case "failed":
      return item.failure ? `${t("失败")} · ${t(item.failure)}` : t("下载失败");
    case "blocked":
      return item.failure ? `${t("已被安全拦截")} · ${t(item.failure)}` : t("已被安全拦截");
    case "cancelled":
      return t("已取消");
    default:
      return "";
  }
}

export function isActiveDownload(item: Pick<DownloadItem, "state">): boolean {
  return item.state === "inProgress" || item.state === "paused";
}

/** Clear never throws away a half-finished file, as in Zigzag. */
export function clearableDownloads(items: DownloadItem[]): DownloadItem[] {
  return items.filter((item) => !isActiveDownload(item));
}

export function activeDownloadCount(items: DownloadItem[]): number {
  return items.filter(isActiveDownload).length;
}

/** The action button on a row, following Zigzag: pause/resume while active,
 * reveal when finished, remove once the transfer cannot continue. */
export type DownloadRowAction = "pause" | "resume" | "cancel" | "reveal" | "remove";

export function downloadRowAction(item: DownloadItem): DownloadRowAction {
  if (item.state === "inProgress") return "pause";
  if (item.state === "paused") return "resume";
  if (item.state === "finished") return "reveal";
  return "remove";
}
