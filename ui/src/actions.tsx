import { useState } from "react";
import { call, type OperationError } from "./api";
import { ErrorBox, announceChange, toOperationError } from "./common";
import type { Want } from "./types";

/** Cancel, which asks once, in the page. */
export function WantActions({ want, onChanged }: { want: Want; onChanged: (want: Want) => void }) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();

  const run = (operation: "want_cancel") => {
    setBusy(true);
    setError(undefined);
    call<Want>(operation, { want_id: want.id })
      .then((changed) => {
        setConfirming(false);
        onChanged(changed);
        announceChange();
      })
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };

  return (
    <span className="want-actions">
      {confirming ? (
        <span className="confirm" role="alert">
          <button type="button" className="danger" disabled={busy} onClick={() => run("want_cancel")}>
            Cancel want, keep files
          </button>{" "}
          <button type="button" disabled={busy} onClick={() => setConfirming(false)}>
            Keep want
          </button>
        </span>
      ) : (
        <button type="button" disabled={busy} onClick={() => setConfirming(true)}>
          Cancel want…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </span>
  );
}
