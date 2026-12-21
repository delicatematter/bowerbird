import { useEffect, useState } from "react";
import { ErrorBox, useAction } from "./common";
import { Switch } from "./switch";

/** A Switch saved as soon as it is flipped: it reads the new value at once, busy until the save answers (#2192). */
export function SavedSwitch(props: { on: boolean; label: string; disabled?: boolean; onSet: (on: boolean) => Promise<unknown> }) {
  const action = useAction();
  const [flipped, setFlipped] = useState<boolean>();
  // The server's value replaces the flip once it answers or refuses; a retry's cleared error keeps the flip.
  useEffect(() => setFlipped(undefined), [props.on]);
  useEffect(() => {
    if (action.error) setFlipped(undefined);
  }, [action.error]);
  const set = (on: boolean) => {
    setFlipped(on);
    action.run(() => props.onSet(on));
  };
  return (
    <>
      <Switch on={flipped ?? props.on} label={props.label} busy={action.pending} disabled={props.disabled} onChange={set} />
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}
