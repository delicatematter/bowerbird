import { AskDelete, type Delete } from "./delete";

// The gray bin that deletes a row; red on hover or press.
export function Bin() {
  return (
    <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2.5 4h11M6 4V2.5h4V4M4 4l.7 9.5h6.6L12 4M6.5 6.5v4.5M9.5 6.5v4.5" />
    </svg>
  );
}

/** Deletes a row, once its dialog is answered: there is no bin that asks nothing. `remove`: the wider one of a value's list rows. */
export function BinButton({ disabled, remove, ...asked }: Delete & { disabled?: boolean; remove?: boolean }) {
  const { what, word = "Delete" } = asked;
  return (
    <AskDelete
      {...asked}
      button={(ask) => (
        <button type="button" className={remove ? "remove bin-button" : "bin-button"} title={remove ? word : undefined} aria-label={`${word} ${what}`} disabled={disabled} onClick={ask}>
          <Bin />
        </button>
      )}
    />
  );
}
