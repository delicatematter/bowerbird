// The newest progress of each Download the Live stream carried, which pages draw over their
// own copy instead of re-reading.
import type { LiveMessage } from "./live-hub";
import type { DownloadProgress, DownloadSummary, Job, Nudge, TitleReadOutput } from "./types";
import { downloadWord } from "./words.ts";

const downloads = new Map<string, DownloadProgress>();

export function keepDownloads(change: LiveMessage) {
  if (change.kind === "reload") downloads.clear();
  if (change.kind !== "nudge") return;
  if (change.nudge.name === "download") downloads.set(change.nudge.download.client_download_id, change.nudge.download);
  if (change.nudge.name === "downloads") {
    for (const download of change.nudge.downloads) downloads.set(download.client_download_id, download);
  }
}

/** The stream's copy of a Download when it has one. Only a read knows it is stopping: the stream never says. */
export function liveDownload(download: DownloadProgress): DownloadProgress {
  const live = downloads.get(download.client_download_id);
  return live ? { ...live, stopping: download.stopping } : download;
}

/** A running Job whose Release is taken, whether or not the client says anything of its Download yet. */
export const fetching = (job: Pick<Job, "stage" | "shadowed_at">) => job.stage === "fetch" && job.shadowed_at === null;

/** One not in the client yet: it reads Queued, and can be canceled. */
export const unsent = (job: Pick<Job, "stage" | "client_download_id" | "shadowed_at">) => fetching(job) && job.client_download_id === null;

/** A `download_list` row with the stream's newest figures, while the client still has it running: the stream
 * stops carrying a Download once it leaves Fetch, so its last copy goes stale. */
export function liveSummary(summary: DownloadSummary): DownloadSummary {
  const live = downloads.get(summary.client_download_id);
  if (!live || summary.state === "completed") return summary;
  const { client_download_id: _id, part_ids: _parts, reported_at: _at, stopping: _stopping, ...figures } = live;
  // The stream carries only what a running Job watches: complete, it is on its way into the Library.
  return { ...summary, ...figures, moving: live.state === "completed" };
}

/** `download_list` asks the client, so it is re-read only when a Download may have come or gone, and on a `reload`:
 * a page's save sends one, so a saved client address is tested at once. The hub's fallback poll sends one too while
 * the stream is down. Progress comes from the stream. */
export function rereadsDownloadList(change: LiveMessage): boolean {
  return change.kind === "event" || change.kind === "reload" || (change.kind === "nudge" && change.nudge.name === "job");
}

/** Whether the Library re-reads its Titles on a change. Its cards draw progress from the stream, so neither a batch
 * nor a Download it already shows needs one. A raised Warning does: its Warning filter runs in the page. */
export function rereadsLibrary(change: LiveMessage, shown: (clientDownloadId: string) => boolean): boolean {
  if (change.kind === "nudge") {
    const { nudge } = change;
    if (nudge.name === "feed" || nudge.name === "feedback" || nudge.name === "downloads" || nudge.name === "restarting" || nudge.name === "tuner_search" || nudge.name === "release_list" || nudge.name === "scan_progress" || nudge.name === "cleanup") return false;
    if (nudge.name === "download") return !shown(nudge.download.client_download_id);
    return true;
  }
  return !(change.kind === "event" && change.event.name === "config.updated");
}

/** Whether a Nudge moves what a Title's page shows: a Job moving, a Task ending (a move that failed has no Event), its metadata read again, a scan ending (it may
 * mark or clear a file not found, which no Event names), or a stored Download for
 * its Parts that the page does not show or shows in another state, since its State and Episodes count a Part
 * `queued` or `downloading` by it. A batch is not stored, so a read would not see it yet. */
export function rereadsTitle(nudge: Nudge, got: Pick<TitleReadOutput, "title" | "seasons" | "downloads">): boolean {
  if (nudge.name === "job" || nudge.name === "task") return true;
  if (nudge.name === "title") return nudge.title_id === got.title.id;
  if (nudge.name === "scan") return !nudge.running;
  if (nudge.name !== "download") return false;
  const { download } = nudge;
  const mine = got.seasons.some((group) => group.parts?.some((part) => download.part_ids.includes(part.id)));
  return mine && wordChanged(download, got.downloads);
}

/** Whether a stored Download reads another word than `shown`'s copy of it, or is not shown: the Want's state and
 * counts move with its word, which the stream alone does not redraw. */
export function wordChanged(download: DownloadProgress, shown: DownloadProgress[]): boolean {
  const drawn = shown.find((d) => d.client_download_id === download.client_download_id);
  return !drawn || downloadWord({ ...download, stopping: drawn.stopping }) !== downloadWord(drawn);
}
