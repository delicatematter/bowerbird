// Every Test and Check button (#2978): a spinner over its word while it runs, at the button's own size, so nothing
// beside it moves (rule 34). The answer is the row's state word, which each caller shows.
import { useState, type Ref } from "react";
import { Spinner } from "./common";

export function TestButton(props: {
  verb?: "Test" | "Check";
  /** The button's accessible name, where a page has more than one. */
  label?: string;
  disabled?: boolean;
  ref?: Ref<HTMLButtonElement>;
  /** Never rejects. */
  ask: () => Promise<unknown>;
}) {
  const verb = props.verb ?? "Test";
  const [asking, setAsking] = useState(false);
  const run = () => {
    if (asking) return;
    setAsking(true);
    void props
      .ask()
      .catch(() => undefined)
      .finally(() => setAsking(false));
  };
  // Busy, not disabled: a disabled button is drawn faded, which reads as unavailable.
  return (
    <button ref={props.ref} type="button" className="test-button" aria-label={props.label} aria-busy={asking || undefined} disabled={props.disabled} onClick={run}>
      <span className="test-word">{verb}</span>
      {asking && <Spinner />}
    </button>
  );
}
