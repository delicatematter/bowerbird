// The one confirm before a Want's cancel, on the Want page, the Title page and a show's season switch (#1905),
// and the canceled Want's way back (#1863). A cancel that worked says Canceled through the Notice (#1881),
// since the pages may leave or redraw what was canceled.
import { call } from "./api";
import { ErrorBox, useAction } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { say, titleNamed } from "./notice";
import type { DownloadProgress, Scope, Title, Want, WantRescopeOutput } from "./types";
import { WANT_STATE_LABEL, cancelWantQuestion } from "./words";

export function CancelWantConfirm(props: {
  title: Title;
  downloads: DownloadProgress[];
  busy: boolean;
  onBack: () => void;
  /** True once the Want is canceled. */
  onCancel: () => Promise<boolean>;
}) {
  const { title, downloads, busy, onBack, onCancel } = props;
  const cancel = () =>
    void onCancel().then((worked) => {
      if (worked) say({ word: WANT_STATE_LABEL.canceled, ...titleNamed(title) });
    });
  return (
    <Confirm as="span" back="Keep Want" busy={busy} onBack={onBack}>
      {cancelWantQuestion(downloads)}{" "}
      <button type="button" className="danger" disabled={busy} onClick={cancel}>
        Cancel Want
      </button>
    </Confirm>
  );
}

/** Cancel Want…, which asks once, in the page. */
export function CancelWant(props: { want: Pick<Want, "id" | "title">; downloads: DownloadProgress[]; onChanged?: (want: Want) => void }) {
  const { want, downloads, onChanged } = props;
  const confirm = useConfirm();
  const { pending: busy, error, run } = useAction();
  return (
    <span className="want-actions">
      {confirm.asking ? (
        <CancelWantConfirm
          title={want.title}
          downloads={downloads}
          busy={busy}
          onBack={confirm.back}
          onCancel={() =>
            run(
              () => call<Want>("want_cancel", { want_id: want.id }),
              (changed) => {
                confirm.done();
                onChanged?.(changed);
              },
            )
          }
        />
      ) : (
        <button ref={confirm.opener} type="button" disabled={busy} onClick={() => confirm.ask(true)}>
          Cancel Want…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </span>
  );
}

/** Asks for the Scope the Want had before its cancel, as the server serves it. Reversible, so no confirm. */
export function AskAgain(props: { want: Pick<Want, "id">; scope: Scope; onAsked?: () => void }) {
  const { want, scope, onAsked } = props;
  const { pending: busy, error, run } = useAction();
  return (
    <>
      <button
        type="button"
        className="primary"
        disabled={busy}
        onClick={() => run(() => call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope }), onAsked)}
      >
        Ask again
      </button>
      {error && <ErrorBox error={error} />}
    </>
  );
}
