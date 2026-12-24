// The one line of buttons under every setup step: what applies it at the left, Skip alone at the right.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ErrorBox, Spinner, toOperationError } from "./common";
import { SubmitButton } from "./form-hold";
import { CheckIcon } from "./icons";
import { pressNext, type NextMark } from "./onboarding";
import type { OperationError } from "./types";
import { STEP_MARK_WORDS } from "./words";

/** How long the check beside Next is seen before the next step opens. */
const SEEN_MS = 700;

export type StepNext = {
  mark?: NextMark;
  /** What the last press threw. */
  error?: OperationError;
  /** False once the step is left, for work that waits. */
  stands: () => boolean;
  /** `seen`: how long the check stands. */
  press: (apply: () => Promise<boolean>, seen?: number) => void;
};

/** A step's Next: `go` opens the following step once what `press` applies is confirmed. */
export function useStepNext(go: () => void): StepNext {
  const [mark, setMark] = useState<NextMark>();
  const [error, setError] = useState<OperationError>();
  const here = useRef(true);
  const latest = useRef(go);
  latest.current = go;
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
    };
  }, []);
  const stands = () => here.current;
  const press = (apply: () => Promise<boolean>, seen = SEEN_MS) =>
    void pressNext({ apply, mark: setMark, failed: (why) => setError(why === undefined ? undefined : toOperationError(why)), seen: () => new Promise((done) => setTimeout(done, seen)), stands, go: () => latest.current() });
  return { mark, error, stands, press };
}

export function StepButtons(props: {
  next: StepNext;
  /** Nothing to confirm yet. */
  disabled?: boolean;
  /** Work the step started by itself. */
  busy?: boolean;
  onNext: () => void;
  /** A button before Next. */
  before?: ReactNode;
  /** Beside Next, before the mark. */
  note?: ReactNode;
  skip: ReactNode;
}) {
  const { next, busy } = props;
  const working = next.mark === "working" || busy;
  return (
    <>
      {next.error && <ErrorBox error={next.error} />}
      <div className="actions step-buttons">
        {props.before}
        <SubmitButton disabled={props.disabled || busy || !!next.mark} onClick={props.onNext}>
          Next
        </SubmitButton>
        {props.note}
        <span className="step-mark" role="status">
          {working ? (
            <Spinner />
          ) : (
            next.mark === "confirmed" && (
              <span className="tone-success" role="img" aria-label={STEP_MARK_WORDS.done}>
                <CheckIcon />
              </span>
            )
          )}
        </span>
        <span className="step-skip">{props.skip}</span>
      </div>
    </>
  );
}
