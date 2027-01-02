// What a form's fields refuse holds its Save: a refusal drawn or known anywhere in a `FormHold` disables every
// SaveButton and SubmitButton in it, so no page keeps count (design language rule 60). One anywhere in a step of setup
// holds its Next too (rule 72).
import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, type FocusEvent, type ReactNode } from "react";
import type { AnyText } from "./free-text";
import { afterPress } from "./press";
import { refusalShows } from "./refusals";

/** A wrong value says why once typing stops this long. */
const PAUSE_MS = 700;

type Hold = {
  held: boolean;
  add: () => () => void;
  /** Once a save was tried, refusals show in fields never left too. */
  tried: boolean;
  attempt: (tried: boolean) => void;
};

const AddContext = createContext<Hold["add"] | undefined>(undefined);
const HeldContext = createContext(false);
const StepAddContext = createContext<Hold["add"] | undefined>(undefined);
const StepHeldContext = createContext(false);
const StepAskContext = createContext<Hold["add"] | undefined>(undefined);
const StepAsksContext = createContext(false);
const TriedContext = createContext(false);

/** One form's hold, for the component that owns the form: `held` while any field in its `FormHold` is refused. */
export function useFormHold(): Hold {
  const [count, setCount] = useState(0);
  const [tried, attempt] = useState(false);
  const add = useCallback(() => {
    setCount((n) => n + 1);
    return () => setCount((n) => n - 1);
  }, []);
  return { held: count > 0, add, tried, attempt };
}

/** One form. A form inside another, as a dialog on a page, holds its own Save alone. */
export function FormHold({ hold, children }: { hold?: Hold; children: ReactNode }) {
  const own = useFormHold();
  const { held, add, tried } = hold ?? own;
  return (
    <AddContext.Provider value={add}>
      <HeldContext.Provider value={held}>
        <TriedContext.Provider value={tried}>{children}</TriedContext.Provider>
      </HeldContext.Provider>
    </AddContext.Provider>
  );
}

/** One step of setup, around every form in it. */
export function StepHold({ children }: { children: ReactNode }) {
  const { held, add } = useFormHold();
  const { held: asks, add: ask } = useFormHold();
  return (
    <StepAddContext.Provider value={add}>
      <StepAskContext.Provider value={ask}>
        <StepHeldContext.Provider value={held}>
          <StepAsksContext.Provider value={asks}>{children}</StepAsksContext.Provider>
        </StepHeldContext.Provider>
      </StepAskContext.Provider>
    </StepAddContext.Provider>
  );
}

/** Whether anything in the step around is refused. */
export const useStepHeld = () => useContext(StepHeldContext);

/** Whether a Connect in the step around has no answer yet. */
export const useStepAsks = () => useContext(StepAsksContext);

/** Holds the step's Next while `asking`: what a Connect has not answered yet cannot be gone on from. */
export function useStepAsk(asking: boolean) {
  const ask = useContext(StepAskContext);
  useLayoutEffect(() => (asking && ask ? ask() : undefined), [asking, ask]);
}

/** Whether a field of the form around is refused. */
export const useHeld = () => useContext(HeldContext);

/** Holds the form around, and the step, while `refused`. */
export function useHold(refused: boolean) {
  const add = useContext(AddContext);
  const addToStep = useContext(StepAddContext);
  // Before the paint, so no Save shows ready beside a refusal.
  useLayoutEffect(() => (refused && add ? add() : undefined), [refused, add]);
  useLayoutEffect(() => (refused && addToStep ? addToStep() : undefined), [refused, addToStep]);
}

/**
 * A field's own refusal: it holds the form at once, and comes back once it is time to say it (`refusalShows`), never
 * at the first key. `typed` is what the field holds. The second value goes on the field's `onBlur`.
 */
export function useRefusal<Refusal extends AnyText>(refusal: Refusal | undefined, typed: unknown): [Refusal | undefined, (event: FocusEvent) => void] {
  useHold(refusal !== undefined);
  const tried = useContext(TriedContext);
  const [left, setLeft] = useState(false);
  const [paused, setPaused] = useState(false);
  const now = JSON.stringify(typed);
  const first = useRef(now);
  useEffect(() => {
    if (now === first.current) return;
    const timer = setTimeout(() => afterPress(() => setPaused(true)), PAUSE_MS);
    return () => clearTimeout(timer);
  }, [now]);
  // From one input of the field to its next is not leaving it.
  const leave = (event: FocusEvent) => {
    if (!event.currentTarget.contains(event.relatedTarget)) afterPress(() => setLeft(true));
  };
  return [refusalShows(refusal, { left, paused, tried }) ? refusal : undefined, leave];
}

/** A form's one button where it has no Save beside a Cancel, as sign-in's. */
export function SubmitButton({ disabled, children }: { disabled?: boolean; children: ReactNode }) {
  const held = useHeld();
  return (
    <button type="submit" className="primary" disabled={disabled || held}>
      {children}
    </button>
  );
}
