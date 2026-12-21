import type { Ref } from "react";

// The gray bin that deletes a row; red on hover or press.
export function Bin() {
  return (
    <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2.5 4h11M6 4V2.5h4V4M4 4l.7 9.5h6.6L12 4M6.5 6.5v4.5M9.5 6.5v4.5" />
    </svg>
  );
}

// `remove`: the wider bin of a value's list rows in Settings.
export function BinButton(props: { label: string; onClick?: () => void; opener?: Ref<HTMLButtonElement>; disabled?: boolean; remove?: boolean }) {
  return (
    <button
      ref={props.opener}
      type="button"
      className={props.remove ? "remove bin-button" : "bin-button"}
      title={props.remove ? "Remove" : undefined}
      aria-label={props.label}
      disabled={props.disabled}
      onClick={props.onClick}
    >
      <Bin />
    </button>
  );
}
