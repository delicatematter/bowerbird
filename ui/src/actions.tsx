import { useState } from "react";
import { call, type OperationError } from "./api";
import { ErrorBox, announceChange, toOperationError } from "./common";
import { Confirm, useConfirm } from "./confirm";
import type { Want } from "./types";

/** Cancel, which asks once, in the page. */
export function WantActions({ want, onChanged }: { want: Want; onChanged: (want: Want) => void }) {
  const confirm = useConfirm();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();

  const run = (operation: "want_cancel") => {
    setBusy(true);
    setError(undefined);
    call<Want>(operation, { want_id: want.id })
      .then((changed) => {
        confirm.done();
        onChanged(changed);
        announceChange();
      })
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };

  return (
    <span className="want-actions">
      {confirm.asking ? (
        <Confirm as="span" back="Keep want" busy={busy} onBack={confirm.back}>
          <button type="button" className="danger" disabled={busy} onClick={() => run("want_cancel")}>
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
