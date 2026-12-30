
// The counter-clockwise arrow: the one button without words (design language rule 46).
export function ResetIcon() {
  return (
    <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2.5 3v3.5H6M2.8 6.5A5.5 5.5 0 1 1 2.5 8" />
    </svg>
  );
}

/** A Test or Check that passed. */
export function CheckIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M3 8.5 6.5 12 13 4.5" />
    </svg>
  );
}

/** A Test or Check that failed. */
export function CrossIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
      <path d="m4 4 8 8M12 4l-8 8" />
    </svg>
  );
}

/** A Check that passed, with something to know. */
export function AttentionIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
      <path d="M8 3v6M8 12.75v.01" />
    </svg>
  );
}

export function ResetIconButton(props: { onClick?: () => void; disabled?: boolean }) {
  return (
    <button type="button" className="reset-button" aria-label="Reset" title="Reset" disabled={props.disabled} onClick={props.onClick}>
      <ResetIcon />
    </button>
  );
}

export function FolderIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" aria-hidden="true">
      <path d="M1.75 12.5v-9h4.5l1.5 2h6.5v7z" />
    </svg>
  );
}

export function FileIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" aria-hidden="true">
      <path d="M3.5 1.75h5.5l3.5 3.5v9h-9zM9 1.75v3.5h3.5" />
    </svg>
  );
}

/** At the end of a row that opens to its right. */
export function OpensIcon() {
  return (
    <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="m6 3.5 4.5 4.5L6 12.5" />
    </svg>
  );
}
