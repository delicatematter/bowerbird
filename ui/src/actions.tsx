import { call } from "./api";
import { ErrorBox, useAction } from "./common";
import { Confirm, useConfirm } from "./confirm";
import type { Want } from "./types";

/** Cancel, which asks once, in the page. */
export function WantActions({ want, onChanged }: { want: Want; onChanged: (want: Want) => void }) {
  const confirm = useConfirm();
  const { pending: busy, error, run } = useAction();

  return (
    <span className="want-actions">
      {confirm.asking ? (
        <Confirm as="span" back="Keep want" busy={busy} onBack={confirm.back}>
          <button type="button" className="danger" disabled={busy} onClick={() =>
              run(
                () => call<Want>("want_cancel", { want_id: want.id }),
                (changed) => {
                  confirm.done();
                  onChanged(changed);
                },
              )
            }
          >
            Cancel want, keep files
          </button>
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" disabled={busy} onClick={() => confirm.ask(true)}>
          Cancel want…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </span>
  );
}
