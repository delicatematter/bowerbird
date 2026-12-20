import type { Ref } from "react";

// The counter-clockwise arrow: the one button without words (design language rule 46).
export function ResetIcon() {
  return (
    <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2.5 3v3.5H6M2.8 6.5A5.5 5.5 0 1 1 2.5 8" />
    </svg>
  );
}

export function ResetIconButton(props: { onClick?: () => void; opener?: Ref<HTMLButtonElement>; disabled?: boolean }) {
  return (
    <button ref={props.opener} type="button" className="reset-button" aria-label="Reset" title="Reset" disabled={props.disabled} onClick={props.onClick}>
      <ResetIcon />
    </button>
  );
}
