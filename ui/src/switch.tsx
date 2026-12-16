import type { Ref } from "react";

/**
 * Every on/off value on every page (#959). `busy` while its change saves: it reads its new value at full strength
 * and takes no click; `disabled` is drawn faded, which reads as unavailable (#2192).
 */
export function Switch(props: {
  on: boolean;
  label: string;
  onChange: (on: boolean) => void;
  disabled?: boolean;
  busy?: boolean;
  describedBy?: string;
  ref?: Ref<HTMLButtonElement>;
}) {
  return (
    <button
      ref={props.ref}
      type="button"
      role="switch"
      className="switch"
      aria-checked={props.on}
      aria-label={props.label}
      aria-describedby={props.describedBy}
      aria-busy={props.busy || undefined}
      disabled={props.disabled}
      onClick={() => props.busy || props.onChange(!props.on)}
    />
  );
}
