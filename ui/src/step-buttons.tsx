// The one line of buttons under every setup step: what applies it at the left, Skip alone at the right.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ErrorBox, Spinner, toOperationError } from "./common";
import { ButtonPrimary } from "./button";
import { useStepAsks, useStepHeld } from "./form-hold";
import { CheckIcon } from "./icons";
import { canGoOn, pressNext, type NextMark, type StepNow } from "./onboarding";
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
  /** What the step holds; what its fields refuse and its Connects ask is known by itself (`StepHold`). */
  now: Omit<StepNow, "refused"> & { refused?: boolean };
  /** Work the step started by itself. */
  busy?: boolean;
  onNext: () => void;
  /** The button that does the step's work, before Next. */
  work?: ReactNode;
  /** Beside Next, until its mark takes the place. */
  note?: ReactNode;
  skip: ReactNode;
}) {
  const { next, busy, now } = props;
  const held = useStepHeld();
  const asks = useStepAsks();
  const working = next.mark === "working" || busy;
  return (
    <>
      {next.error && <ErrorBox error={next.error} />}
      <div className="actions step-buttons">
        {props.work}
        <ButtonPrimary disabled={busy || !!next.mark || !canGoOn({ ...now, asking: asks || now.asking, refused: held || !!now.refused })} onClick={props.onNext}>
          Next
        </ButtonPrimary>
        {!next.mark && props.note}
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
