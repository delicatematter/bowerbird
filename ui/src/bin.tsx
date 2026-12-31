import type { ReactNode } from "react";
import { deleteOf, useConfirm } from "./confirm";
import { Help } from "./help";
import type { Off } from "./want-actions";
import type { DeleteWord } from "./words";

// The gray bin that deletes a row; red on hover or press.
export function Bin() {
  return (
    <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2.5 4h11M6 4V2.5h4V4M4 4l.7 9.5h6.6L12 4M6.5 6.5v4.5M9.5 6.5v4.5" />
    </svg>
  );
}

type Props = {
  /** The thing, by kind and name: `Profile 2160p-compressed`. */
  what: string;
  /** `Delete` when it is gone, `Remove` when it stays elsewhere. */
  word?: DeleteWord;
  /** Sends it, or drafts it until Save; as `onConfirm` of a `ConfirmDialog`. */
  onDelete: () => unknown;
  /** Why it cannot be deleted: only Cancel shows. */
  refused?: ReactNode;
  /** What else goes. */
  text?: ReactNode;
  disabled?: boolean;
  /** It cannot act: it stays, faded, and its tooltip says why. */
  off?: Off;
  /** The wider one of a value's list rows. */
  remove?: boolean;
};

/** Deletes a row, once its confirm is answered: there is no bin that asks nothing. */
export function BinButton({ what, word = "Delete", onDelete, refused, text, disabled, off, remove }: Props) {
  const asked = deleteOf(what, word);
  const { press, dialog } = useConfirm(refused == null ? { ...asked, text } : { title: asked.title, text: refused }, onDelete);
  if (off) return <Help {...off} about="" head={<Bin />} label={`${word} ${what}`} className="bin-button" off />;
  return (
    <>
      <button type="button" className={remove ? "remove bin-button" : "bin-button"} title={remove ? word : undefined} aria-label={`${word} ${what}`} disabled={disabled} onClick={press}>
        <Bin />
      </button>
      {dialog}
    </>
  );
}
