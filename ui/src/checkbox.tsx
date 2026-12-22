import type { Ref } from "react";

/** In a table row it is a tick; everywhere else it is a switch (docs/design-language.md, rule 6). There is no third. */
export type CheckboxType = "inside-table-row" | "switch";

/**
 * Every on/off value on every page (#959). `busy` while its change saves: it reads its new value at full strength
 * and takes no click; `disabled` is drawn faded, which reads as unavailable (#2192).
 */
export function Checkbox(props: {
  type: CheckboxType;
  on: boolean;
  label: string;
  /** Left out where the list around it takes the click. */
  onChange?: (on: boolean) => void;
  /** Changed and not applied, where its row is not marked so. */
  pending?: boolean;
  disabled?: boolean;
  busy?: boolean;
  describedBy?: string;
  ref?: Ref<HTMLButtonElement>;
}) {
  const inRow = props.type === "inside-table-row";
  return (
    <button
      ref={props.ref}
      type="button"
      role={inRow ? "checkbox" : "switch"}
      className={`${inRow ? "tick" : "switch"}${props.pending ? " pending" : ""}`}
      aria-checked={props.on}
      aria-label={props.label}
      aria-describedby={props.describedBy}
      aria-busy={props.busy || undefined}
      disabled={props.disabled}
      onClick={() => props.busy || props.onChange?.(!props.on)}
    />
  );
}
