// A running Download Bowerbird added: its Release and bar, and Cancel, which removes it with its files.
import { call } from "./api";
import { ErrorBox, useAction } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { navigate } from "./router";
import { TrackerName } from "./tracker-names";
import type { TitleCancelDownloadOutput, JobListOutput } from "./types";
import { CANCEL_AND_REMOVE_LABEL, SELECT_DIFFERENT_LABEL, type DownloadWordOf, isMoving, sizeLabel } from "./words";

/** What came down so far: the confirm names it, since a Tracker counts it. */
type Figures = { bytes_done: number | null; bytes: number | null };

function Question({ tracker, download, hitAndRun }: { tracker: string; download: Figures; hitAndRun: string | null }) {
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
      {of} came from <TrackerName id={tracker} />.{hitAndRun && <span className="tone-error"> {hitAndRun}</span>}
    </span>
  );
}

/** With no Job there is nothing to cancel, and no button. */
type CancelProps = { jobId?: string; titleId: string; download?: Figures & DownloadWordOf };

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
 * Cancel…, and while asked its confirm, apart: in a table the confirm takes a row of its own, so no column narrows.
 * The Tracker and the Want are read when asked: only `job_list` serves them.
 */
export function useCancelDownload(props: CancelProps) {
  const { jobId, titleId, download } = props;
  const confirm = useConfirm<{ tracker: string; wantId: string | null; hitAndRun: string | null }>();
  const action = useAction();
  // A Job missing from the list has ended: nothing to cancel, so nothing to ask.
  const ask = () =>
    action.run(
      async () => {
        const listed = await call<JobListOutput>("job_list", { title_id: titleId, state: "running" });
        const job = listed.items.find((one) => one.id === jobId);
        return job?.indexer_id ? { tracker: job.indexer_id, wantId: job.want_id, plan: await call<TitleCancelDownloadOutput>("title_cancel_download", { job_id: jobId, plan: true }) } : undefined;
      },
      (asked) => {
        if (asked) confirm.ask({ tracker: asked.tracker, wantId: asked.wantId, hitAndRun: asked.plan.hit_and_run });
      },
    );
  const cancel = (then: () => void) =>
    action.run(
      () => call<TitleCancelDownloadOutput>("title_cancel_download", { job_id: jobId }),
      () => {
        confirm.done();
        then();
      },
    );
  const wantId = confirm.asking?.wantId;
  return {
    // A Stopping Download leaves the client by itself; one moving into the Library goes on.
    opener: jobId !== undefined && !(download && (download.stopping || isMoving(download))) && (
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
            <button type="button" disabled={action.pending} onClick={() => cancel(() => navigate(`/titles/${titleId}?pick=1`))}>
              {SELECT_DIFFERENT_LABEL}
            </button>
          )
        }
      >
        <Question tracker={confirm.asking.tracker} hitAndRun={confirm.asking.hitAndRun} download={download ?? { bytes: null, bytes_done: null }} />
      </Confirm>
    ),
    error: action.error && <ErrorBox error={action.error} />,
  };
}
