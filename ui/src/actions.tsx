import { useState } from "react";
import { call, type OperationError } from "./api";
import { ErrorBox, announceChange, toOperationError } from "./common";
import type { Want } from "./types";

/** Pause, resume and cancel. Cancel is final, so it asks once, in the page. */
export function WantActions({ want, onChanged }: { want: Want; onChanged: (want: Want) => void }) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();

  if (want.state === "cancelled") return null;

  const run = (operation: "want_pause" | "want_resume" | "want_cancel") => {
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
          Stop getting this for good? Files already in the library stay.{" "}
          <button type="button" className="danger" disabled={busy} onClick={() => run("want_cancel")}>
            Cancel the Want
          </button>{" "}
          <button type="button" disabled={busy} onClick={() => setConfirming(false)}>
            Keep it
          </button>
        </span>
      ) : (
        <>
          {want.state === "paused" ? (
            <button type="button" disabled={busy} onClick={() => run("want_resume")}>
              Resume
            </button>
          ) : (
            // A fulfilled Want has nothing left to pause.
            want.state !== "fulfilled" && (
              <button type="button" disabled={busy} onClick={() => run("want_pause")}>
                Pause
              </button>
            )
          )}
          <button type="button" disabled={busy} onClick={() => setConfirming(true)}>
            Cancel…
          </button>
        </>
      )}
      {error && <ErrorBox error={error} />}
    </span>
  );
}
