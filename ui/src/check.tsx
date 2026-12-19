/** A list filter that is on or off, such as the Library's Locked and Warning: a plain checkbox (#2794). A value is a `Switch`. */
export function Check(props: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  return (
    <label className="filter-check">
      <input type="checkbox" checked={props.on} onChange={(event) => props.onChange(event.target.checked)} />
      {props.label}
    </label>
  );
}
