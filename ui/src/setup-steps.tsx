import { CheckIcon, CrossIcon } from "./icons";
import type { StepMark } from "./onboarding";
import { Link } from "./router";
import { STEP_MARK_WORDS } from "./words";

/** `mark` is missing while a step is still to do. `word` stands under the title: what was left out, or what a failed step's check found. `closed` cannot be opened yet. */
export type SetupStep = { title: string; to: string; mark?: StepMark; word?: string; closed?: boolean };

/** Setup's steps on a line that fills as they are done. `current` is the open one. A narrow window shows the circles alone. */
export function SetupSteps({ steps, current }: { steps: SetupStep[]; current: string }) {
  return (
    <ol className="setup-steps" aria-label="Steps">
      {steps.map((step, index) => {
        const open = step.to === current;
        const mark = open ? undefined : step.mark;
        const inner = (
          <>
            <span className="setup-step-sign">{mark === "done" ? <CheckIcon /> : mark === "failed" ? <CrossIcon /> : mark === "skipped" ? null : index + 1}</span>
            <span className="setup-step-text">
              {step.title}
              {mark === "done" && <span className="visually-hidden"> {STEP_MARK_WORDS.done}</span>}
              {mark === "skipped" && <span className="setup-step-word">{step.word}</span>}
              {mark === "failed" && <span className="setup-step-word tone-error">{step.word}</span>}
            </span>
          </>
        );
        return (
          <li key={step.to} className={open ? "current" : mark}>
            {step.closed ? (
              <span className="setup-step closed" title={step.title} aria-disabled="true">
                {inner}
              </span>
            ) : (
              <Link to={step.to} className="setup-step" title={step.title} current={open}>
                {inner}
              </Link>
            )}
          </li>
        );
      })}
    </ol>
  );
}
