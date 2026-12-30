// The one question before a dangerous action: a dialog with its own words and button names. A button asks it by its `confirm` (button.tsx).
import { useEffect, useRef, useState, type ReactNode, type SyntheticEvent } from "react";
import { ButtonDanger, ButtonPrimary } from "./button";
import { ErrorBox, announceChange, toOperationError } from "./common";
import { Modal } from "./modal";
import type { OperationError } from "./types";
import { DELETING_LABEL, type DeleteWord } from "./words";

export type Confirm = {
  /** The question, naming the thing: `Delete Profile 2160p-compressed?`. */
  title: string;
  /** What is lost. */
  text?: ReactNode;
  /** Anything more than a text: a list, a choice. */
  children?: ReactNode;
  /** The button that does it. Absent when it cannot be done: only the way out shows. */
  action?: string;
  /** What that button reads while it runs. */
  doing?: string;
  /** The way out's name. */
  cancel?: string;
  /** Nothing is deleted or destroyed: the button is not red. */
  harmless?: boolean;
  /** Still working out what it will do: it cannot be confirmed yet. */
  busy?: boolean;
  /** Another way to go, before the action. */
  other?: { name: string; onPress: () => void };
  /** The size and layout of `children` that need more room. */
  className?: string;
};

/** The confirm of a delete. `Delete` when the thing is gone, `Remove` when it stays elsewhere. */
export const deleteOf = (what: string, word: DeleteWord = "Delete") => ({ title: `${word} ${what}?`, action: word as string, doing: DELETING_LABEL[word] }) satisfies Confirm;

const stop = (event: SyntheticEvent) => event.stopPropagation();

/**
 * The dialog itself, for a question no button can ask: one read from the server first, or one a save or a link asks.
 * While `onConfirm`'s promise runs the dialog stays; false or a throw keeps it open, else `onClose` follows. Focus starts on
 * the way out, so a second Enter does nothing.
 */
export function ConfirmDialog(props: Confirm & { onConfirm: () => unknown; onClose: () => void }) {
  const { title, text, children, action, doing, cancel = "Cancel", harmless, busy = false, other, className = "confirm-dialog", onConfirm, onClose } = props;
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<OperationError>();
  const safe = useRef<HTMLButtonElement>(null);
  useEffect(() => safe.current?.focus(), []);
  const go = async () => {
    setError(undefined);
    try {
      const work = onConfirm();
      if (work instanceof Promise) {
        setRunning(true);
        if ((await work) === false) return;
        announceChange();
      }
      onClose();
    } catch (failed) {
      setError(toOperationError(failed));
    } finally {
      setRunning(false);
    }
  };
  const close = () => !running && onClose();
  const Action = harmless ? ButtonPrimary : ButtonDanger;
  return (
    // React sends the dialog's events on to the row or form it was asked in, which must not act on them.
    <span hidden onClick={stop} onSubmit={stop} onChange={stop} onPointerDown={stop}>
      <Modal
        label={title}
        className={className}
        busy={busy || running}
        onClose={close}
        onKeyDown={(event) => {
          event.stopPropagation();
          if (event.key !== "Escape") return;
          event.preventDefault();
          close();
        }}
      >
        <div className="dialog-head">
          <h2>{title}</h2>
        </div>
        {text && <p>{text}</p>}
        {children}
        <div className="actions">
          {other && (
            <button type="button" disabled={running} onClick={other.onPress}>
              {other.name}
            </button>
          )}
          {action !== undefined && (
            <Action disabled={busy || running} onClick={() => void go()}>
              {running && doing ? doing : action}
            </Action>
          )}
          <button ref={safe} type="button" disabled={running} onClick={close}>
            {cancel}
          </button>
        </div>
        {error && <ErrorBox error={error} />}
      </Modal>
    </span>
  );
}

/** What a button does when pressed: `onClick`, asked first when it has a `confirm`. `dialog` is drawn beside the button. */
export function useConfirm(confirm: Confirm | undefined, onClick: (() => unknown) | undefined): { press: () => void; dialog: ReactNode } {
  const [asking, setAsking] = useState(false);
  return {
    press: () => (confirm ? setAsking(true) : void onClick?.()),
    dialog: confirm && asking && <ConfirmDialog {...confirm} onConfirm={() => onClick?.()} onClose={() => setAsking(false)} />,
  };
}
