// A running Download Bowerbird added: its Release and bar, and Cancel, which removes it with its files and blocks its Release
// (#1517, #1899).
import { call } from "./api";
import { ChosenWhy } from "./chosen-why";
import { DownloadBar, ErrorBox, useAction, ReleaseName } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { liveDownload } from "./live";
import { navigate } from "./router";
import { TrackerName } from "./tracker-names";
import type { DownloadCancelOutput, DownloadProgress, Job, JobListOutput } from "./types";
import { CANCEL_AND_REMOVE_LABEL, SELECT_DIFFERENT_LABEL, sizeLabel } from "./words";

/** A Title's running Download on its Title and Want pages: its Release by name, its bar and Cancel. */
export function RunningDownload(props: { titleId: string; jobs: Job[]; download: DownloadProgress }) {
  const { titleId, jobs, download } = props;
  const job = jobs.find((one) => one.client_download_id === download.client_download_id);
  return (
    <>
      {job?.release_name && <ReleaseName name={job.release_name} />}
      {job?.release_name && <ChosenWhy jobId={job.id} compare />}
      <DownloadBar download={download} />
      {/* A Stopping Download leaves the client by itself. */}
      {job && !download.stopping && <CancelDownload jobId={job.id} titleId={titleId} download={liveDownload(download)} />}
    </>
  );
}

/** What came down so far: the confirm names it, since a Tracker counts it. */
type Figures = { bytes_done: number | null; bytes: number | null };

function Question({ tracker, download }: { tracker: string; download: Figures }) {
  const done = download.bytes_done ?? 0;
  const of = download.bytes ? ` of ${sizeLabel(download.bytes)}` : "";
  return done === 0 ? (
    // One span: in the Confirm's flex row each loose text node is an item of its own, gapped from the name.
    <span>
      Cancel and delete it? Nothing came from <TrackerName id={tracker} /> yet.
    </span>
  ) : (
    <span>
      Cancel and delete it? {sizeLabel(done)}
      {of} came from <TrackerName id={tracker} />.
    </span>
  );
}

type CancelProps = { jobId: string; titleId: string; download: Figures };

/** Cancel…, then the confirm in its place. */
export function CancelDownload(props: CancelProps) {
  const { opener, asking, error } = useCancelDownload(props);
  return (
    <div className="cancel-download">
      {asking ?? opener}
      {error}
    </div>
  );
}

/**
 * Cancel…, and while asked its confirm, apart: in a table the confirm takes a row of its own, so no column narrows (#2209).
 * The Tracker and the Want are read when asked: only `job_list` serves them.
 */
export function useCancelDownload(props: CancelProps) {
  const { jobId, titleId, download } = props;
  const confirm = useConfirm<{ tracker: string; wantId: string | null }>();
  const action = useAction();
  // A Job missing from the list has ended: nothing to cancel, so nothing to ask.
  const ask = () =>
    action.run(
      () => call<JobListOutput>("job_list", { title_id: titleId, state: "running" }),
      (listed) => {
        const job = listed.items.find((one) => one.id === jobId);
        if (job?.indexer_id) confirm.ask({ tracker: job.indexer_id, wantId: job.want_id });
      },
    );
  const cancel = (then: () => void) =>
    action.run(
      () => call<DownloadCancelOutput>("download_cancel", { job_id: jobId }),
      () => {
        confirm.done();
        then();
      },
    );
  const wantId = confirm.asking?.wantId;
  return {
    opener: (
      <button ref={confirm.opener} type="button" disabled={action.pending} onClick={ask}>
        Cancel…
      </button>
    ),
    asking: confirm.asking && (
      <Confirm
        as="span"
        action={action.pending ? "Canceling…" : CANCEL_AND_REMOVE_LABEL}
        busy={action.pending}
        onConfirm={() => cancel(() => {})}
        onBack={confirm.back}
        other={
          wantId && (
            <button type="button" disabled={action.pending} onClick={() => cancel(() => navigate(`/wants/${wantId}?pick=1`))}>
              {SELECT_DIFFERENT_LABEL}
            </button>
          )
        }
      >
        <Question tracker={confirm.asking.tracker} download={download} />
      </Confirm>
    ),
    error: action.error && <ErrorBox error={action.error} />,
  };
}
