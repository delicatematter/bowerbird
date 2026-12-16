// A running Download Bowerbird added: its Release and bar, and Cancel, which removes it with its files and blocks its Release (#1517).
import { call } from "./api";
import { DownloadBar, ErrorBox, useAction, ReleaseName } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { liveDownload } from "./live";
import { TrackerName } from "./tracker-names";
import type { DownloadCancelOutput, DownloadProgress, Job, JobListOutput } from "./types";
import { sizeLabel } from "./words";

/** A Title's running Download on its Title and Want pages: its Release by name, its bar and Cancel. */
export function RunningDownload(props: { titleId: string; jobs: Job[]; download: DownloadProgress }) {
  const { titleId, jobs, download } = props;
  const job = jobs.find((one) => one.client_download_id === download.client_download_id);
  return (
    <>
      {job?.release_name && <ReleaseName name={job.release_name} />}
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

/** Cancel…, then the confirm. The Tracker is read when asked: only `job_list` serves it. */
export function CancelDownload(props: { jobId: string; titleId: string; download: Figures }) {
  const { jobId, titleId, download } = props;
  const confirm = useConfirm<string>();
  const action = useAction();
  // A Job missing from the list has ended: nothing to cancel, so nothing to ask.
  const ask = () =>
    action.run(
      () => call<JobListOutput>("job_list", { title_id: titleId, state: "running" }),
      (listed) => {
        const tracker = listed.items.find((job) => job.id === jobId)?.indexer_id;
        if (tracker) confirm.ask(tracker);
      },
    );
  const cancel = () => action.run(() => call<DownloadCancelOutput>("download_cancel", { job_id: jobId }), confirm.done);
  return (
    <div className="cancel-download">
      {confirm.asking ? (
        <Confirm back="Keep" busy={action.pending} onBack={confirm.back} as="span">
          <Question tracker={confirm.asking} download={download} />{" "}
          <button type="button" className="danger" disabled={action.pending} onClick={cancel}>
            {action.pending ? "Canceling…" : "Cancel download"}
          </button>
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" disabled={action.pending} onClick={ask}>
          Cancel…
        </button>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}
