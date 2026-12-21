/**
 * Every Add: into a list's form, or a row onto a value's list. Its accessible name is `Add <thing>`; `label` is its text
 * where the heading does not name the thing. `quiet` over an empty list, so a page of two empty lists has no two
 * primary Adds, and in a value's rows.
 */
export function AddButton(props: { thing?: string; label?: string; quiet?: boolean; disabled?: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      className={props.quiet ? "add-button" : "primary add-button"}
      aria-label={props.thing === undefined ? undefined : `Add ${props.thing}`}
      disabled={props.disabled}
      onClick={props.onClick}
    >
      {props.label ?? "Add"}
    </button>
  );
}
