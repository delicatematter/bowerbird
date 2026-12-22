import { useEffect, useState } from "react";
import { ErrorBox, useAction } from "./common";
import { Checkbox } from "./checkbox";

/** A tick in a table row, saved as soon as it is clicked: it reads the new value at once, busy until the save answers (#2192). */
export function SavedCheckbox(props: { on: boolean; label: string; disabled?: boolean; onSet: (on: boolean) => Promise<unknown> }) {
  const action = useAction();
  const [clicked, setClicked] = useState<boolean>();
  // The server's value replaces the click once it answers or refuses; a retry's cleared error keeps the click.
  useEffect(() => setClicked(undefined), [props.on]);
  useEffect(() => {
    if (action.error) setClicked(undefined);
  }, [action.error]);
  const set = (on: boolean) => {
    setClicked(on);
    action.run(() => props.onSet(on));
  };
  return (
    <>
      <Checkbox type="inside-table-row" on={clicked ?? props.on} label={props.label} busy={action.pending} disabled={props.disabled} onChange={set} />
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}
