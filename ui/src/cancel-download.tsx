// A running Download Bowerbird added, or one on its way to the client: Cancel, which removes it with its files.
import { useState } from "react";
import { call } from "./api";
import { AskingButton } from "./button";
import { ErrorBox, useAction } from "./common";
import { ConfirmDialog } from "./confirm";
import type { FreeText } from "./free-text";
import { HitAndRuns } from "./hit-and-runs";
import { pickAtParts } from "./release-pick";
import { navigate } from "./router";
import { TrackerName } from "./tracker-names";
import type { DownloadSummary, TitleCancelDownloadOutput, JobListOutput, JobSummary, PartNumber } from "./types";
import { CANCELING_LABEL, CANCEL_AND_REMOVE_LABEL, KEEP_LABEL, SELECT_DIFFERENT_LABEL, type DownloadWordOf, episodesLabel, isMoving, nameAndYear, sizeLabel } from "./words";

/** What came down so far: the confirm names it, since a Tracker counts it. */
type Figures = { bytes_done: number | null; bytes: number | null };

function Lost({ tracker, download }: { tracker: string; download?: Figures }) {
  const done = download?.bytes_done ?? 0;
  return done === 0 ? (
    <>
      Nothing came from <TrackerName id={tracker} /> yet
    </>
  ) : (
    <>
      Permanently deletes {sizeLabel(done)}
      {download?.bytes ? ` of ${sizeLabel(download.bytes)}` : ""} from <TrackerName id={tracker} />
    </>
  );
}

/** A cross-seed being checked or downloading, as `download_list` serves it. Its Job placed its own Download, and goes on. */
export function CancelCrossSeed({ jobId, name, download }: { jobId: string; name: string; download: DownloadSummary }) {
  const [asked, setAsked] = useState<{ hitAndRun: FreeText | null }>();
  const planning = useAction();
  const cancel = (plan: boolean) => call<TitleCancelDownloadOutput>("title_cancel_download", { job_id: jobId, cross_seed: download.client_download_id, plan });
  const ask = () => planning.run(async () => ({ hitAndRun: (await cancel(true)).hit_and_run }), setAsked);
  const title = `Cancel the cross-seed of ${name}?`;
  return (
    <>
      <AskingButton waits={planning.pending} onClick={() => void (planning.pending || ask())}>
        Cancel…
      </AskingButton>
      {planning.error && (
        <ConfirmDialog title={title} cancel={KEEP_LABEL} onConfirm={() => undefined} onClose={planning.clear}>
          <ErrorBox error={planning.error} />
        </ConfirmDialog>
      )}
      {asked && (
        <ConfirmDialog
          title={title}
          text={
            <>
              Ends the cross-seed{download.tracker_id && <> to <TrackerName id={download.tracker_id} /></>} and keeps your files
            </>
          }
          action={CANCEL_AND_REMOVE_LABEL}
          doing={CANCELING_LABEL}
          cancel={KEEP_LABEL}
          onConfirm={() => cancel(false)}
          onClose={() => setAsked(undefined)}
        >
          <HitAndRuns lines={asked.hitAndRun ? [asked.hitAndRun] : []} />
        </ConfirmDialog>
      )}
    </>
  );
}

/** The Title's page with Choose open where the Download's episodes are. */
function choosePath(titleId: string, parts: PartNumber[]) {
  const { season, episode } = pickAtParts(parts);
  return `/titles/${titleId}?${new URLSearchParams({ pick: [season, episode].filter((one) => one !== undefined).join(".") })}`;
}

/**
 * Cancel…, which asks once it has read what the cancel ends: only `job_list` serves the Tracker and the Want. With no Job
 * there is nothing to cancel, and no button.
 */
export function CancelDownload({ jobId, titleId, download }: { jobId?: string; titleId: string; download?: Figures & DownloadWordOf }) {
  const [asked, setAsked] = useState<{ job: JobSummary; tracker: string; hitAndRun: FreeText | null }>();
  const reading = useAction();
  // A Job missing from the list has ended: nothing to cancel, so nothing to ask.
  const ask = () =>
    reading.run(
      async () => {
        const listed = await call<JobListOutput>("job_list", { title_id: titleId, state: "running" });
        const job = listed.items.find((one) => one.id === jobId);
        return job?.tracker_id ? { job, tracker: job.tracker_id, hitAndRun: (await call<TitleCancelDownloadOutput>("title_cancel_download", { job_id: jobId, plan: true })).hit_and_run } : undefined;
      },
      setAsked,
    );
  const episodes = asked && episodesLabel(asked.job.part_numbers);
  return (
    <>
      {/* A Stopping Download leaves the client by itself; one moving into the Library goes on. */}
      {jobId !== undefined && !(download && (download.stopping || isMoving(download))) && (
        <AskingButton waits={reading.pending} onClick={() => void (reading.pending || ask())}>
          Cancel…
        </AskingButton>
      )}
      {reading.error && (
        <ConfirmDialog title="Cancel the download?" cancel={KEEP_LABEL} onConfirm={() => undefined} onClose={reading.clear}>
          <ErrorBox error={reading.error} />
        </ConfirmDialog>
      )}
      {asked && (
        <ConfirmDialog
          title={`Cancel the download of ${[nameAndYear(asked.job.title.name, asked.job.title.year), episodes].filter(Boolean).join(" ")}?`}
          text={<Lost tracker={asked.tracker} download={download} />}
          action={CANCEL_AND_REMOVE_LABEL}
          doing={CANCELING_LABEL}
          cancel={KEEP_LABEL}
          // Cancels nothing: the Download goes on until another Release is saved over it.
          other={asked.job.want_id ? { name: SELECT_DIFFERENT_LABEL, onPress: () => (setAsked(undefined), navigate(choosePath(titleId, asked.job.part_numbers))) } : undefined}
          onConfirm={() => call<TitleCancelDownloadOutput>("title_cancel_download", { job_id: jobId })}
          onClose={() => setAsked(undefined)}
        >
          <HitAndRuns lines={asked.hitAndRun ? [asked.hitAndRun] : []} />
        </ConfirmDialog>
      )}
    </>
  );
}
