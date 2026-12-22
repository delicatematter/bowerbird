// The one question before a delete: a dialog that names the thing, its Delete and Cancel. Every bin asks it (bin.tsx).
import { useEffect, useRef, useState, type ReactNode, type SyntheticEvent } from "react";
import { ErrorBox, announceChange, toOperationError } from "./common";
import { ButtonDanger } from "./button";
import { Modal } from "./modal";
import type { OperationError } from "./types";
import { DELETING_LABEL, type DeleteWord } from "./words";

export type Delete = {
  /** The thing, by kind and name: `Profile 2160p-compressed`. */
  what: string;
  /** `Delete` when it is gone, `Remove` when it stays elsewhere. */
  word?: DeleteWord;
  /** Sends it, or drafts it until Save. While a promise runs the dialog stays; false or a throw keeps it open. */
  onDelete: () => unknown;
  /** Why it cannot be deleted: only Cancel shows. */
  refused?: ReactNode;
  /** What else goes, or a choice the delete needs. */
  children?: ReactNode;
};

/** Focus starts on Cancel, so a second Enter deletes nothing. */
export function DeleteDialog({ what, word = "Delete", onDelete, refused, children, onClose }: Delete & { onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const safe = useRef<HTMLButtonElement>(null);
  useEffect(() => safe.current?.focus(), []);
  const go = async () => {
    setError(undefined);
    try {
      const work = onDelete();
      if (work instanceof Promise) {
        setBusy(true);
        if ((await work) === false) return;
        announceChange();
      }
      onClose();
    } catch (failed) {
      setError(toOperationError(failed));
    } finally {
      setBusy(false);
    }
  };
  const close = () => !busy && onClose();
  const question = `${word} ${what}?`;
  return (
    // React sends the dialog's events on to the row or form it was asked in, which must not act on them.
    <span hidden onClick={stop} onSubmit={stop} onChange={stop} onPointerDown={stop}>
      <Modal
        label={question}
        className="delete-dialog"
        onClose={close}
        onKeyDown={(event) => {
          event.stopPropagation();
          if (event.key !== "Escape") return;
          event.preventDefault();
          close();
        }}
      >
        <div className="dialog-head">
          <h2>{question}</h2>
        </div>
        {refused ?? children}
        {error && <ErrorBox error={error} />}
        <div className="actions">
          {refused === undefined && (
            <ButtonDanger disabled={busy} onClick={() => void go()}>
              {busy ? DELETING_LABEL[word] : word}
            </ButtonDanger>
          )}
          <button ref={safe} type="button" disabled={busy} onClick={close}>
            Cancel
          </button>
        </div>
      </Modal>
    </span>
  );
}

const stop = (event: SyntheticEvent) => event.stopPropagation();

/** The button that opens it, for a delete that is not a bin: `button` gets the press. */
export function AskDelete({ button, ...asked }: Delete & { button: (ask: () => void) => ReactNode }) {
  const [asking, setAsking] = useState(false);
  return (
    <>
      {button(() => setAsking(true))}
      {asking && <DeleteDialog {...asked} onClose={() => setAsking(false)} />}
    </>
  );
}
