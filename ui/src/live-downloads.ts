// The newest progress of each Download the Live stream carried, which pages draw over their
// own copy instead of re-reading.
import type { LiveMessage } from "./live-hub";
import type { DownloadProgress, DownloadSummary } from "./types";

const downloads = new Map<string, DownloadProgress>();

export function keepDownloads(change: LiveMessage) {
  if (change.kind === "reload") downloads.clear();
  if (change.kind !== "nudge") return;
  if (change.nudge.name === "download") downloads.set(change.nudge.download.client_download_id, change.nudge.download);
  if (change.nudge.name === "downloads") {
    for (const download of change.nudge.downloads) downloads.set(download.client_download_id, download);
  }
}

/** The stream's copy of a Download when it has one. */
export function liveDownload(download: DownloadProgress): DownloadProgress {
  return downloads.get(download.client_download_id) ?? download;
}

/** A `download_list` row with the stream's newest figures, while the client still has it running: the stream
 * stops carrying a Download once it leaves Fetch, so its last copy goes stale. */
export function liveSummary(summary: DownloadSummary): DownloadSummary {
  const live = downloads.get(summary.client_download_id);
  if (!live || summary.state === "completed" || summary.state === "failed") return summary;
  const { client_download_id: _id, part_ids: _parts, reported_at: _at, ...figures } = live;
  return { ...summary, ...figures };
}

/** `download_list` asks the client, so it is re-read only when a Download may have come or gone; progress comes
 * from the stream. */
export function rereadsDownloadList(change: LiveMessage): boolean {
  return change.kind === "event" || (change.kind === "nudge" && change.nudge.name === "job");
}

/** Whether the Library re-reads its page on a change. Its cards draw progress from the stream, so neither a batch
 * nor a Download it already shows needs one. */
export function rereadsLibrary(change: LiveMessage, shown: (clientDownloadId: string) => boolean): boolean {
  if (change.kind === "nudge") {
    const { nudge } = change;
    if (nudge.name === "feed" || nudge.name === "downloads") return false;
    if (nudge.name === "download") return !shown(nudge.download.client_download_id);
    return true;
  }
  return !(change.kind === "event" && ["config_applied", "feed_gap", "warning_raised"].includes(change.event.name));
}
