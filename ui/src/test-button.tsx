// Every Test and Check button (#2192). The Notice says each answer, so a click whose answer matches what the
// page already shows still gives a sign that it ran.
import { useState, type Ref } from "react";
import { say } from "./notice";
import { ASKED_LABEL, ASKING_LABEL } from "./words";

export function TestButton(props: {
  verb?: keyof typeof ASKED_LABEL;
  /** What it asks, named in the Notice. */
  name: string;
  /** The button's accessible name, where a page has more than one. */
  label?: string;
  disabled?: boolean;
  ref?: Ref<HTMLButtonElement>;
  /** Never rejects: resolves with the answer's word, or undefined to say nothing (a refused input shows at its field). */
  ask: () => Promise<string | undefined>;
}) {
  const verb = props.verb ?? "Test";
  const [asking, setAsking] = useState(false);
  const run = () => {
    if (asking) return;
    setAsking(true);
    void props
      .ask()
      .catch(() => undefined)
      .then((answer) => answer !== undefined && say({ word: ASKED_LABEL[verb], name: props.name, answer }))
      .finally(() => setAsking(false));
  };
  // Busy, not disabled: a disabled button is drawn faded, which reads as unavailable.
  return (
    <button ref={props.ref} type="button" aria-label={props.label} aria-busy={asking || undefined} disabled={props.disabled} onClick={run}>
      {asking ? ASKING_LABEL[verb] : verb}
    </button>
  );
}
