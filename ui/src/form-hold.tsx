// What a form's fields refuse holds its Save: a refusal drawn or known anywhere in a `FormHold` disables every
// SaveButton and SubmitButton in it, so no page keeps count (design language rule 60).
import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, type FocusEvent, type ReactNode } from "react";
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

/** Whether a field of the form around is refused. */
export const useHeld = () => useContext(HeldContext);

/** Holds the form around while `refused`. */
export function useHold(refused: boolean) {
  const add = useContext(AddContext);
  // Before the paint, so no Save shows ready beside a refusal.
  useLayoutEffect(() => (refused && add ? add() : undefined), [refused, add]);
}

/**
 * A field's own refusal: it holds the form at once, and comes back once it is time to say it (`refusalShows`), never
 * at the first key. `typed` is what the field holds. The second value goes on the field's `onBlur`.
 */
export function useRefusal(refusal: string | undefined, typed: unknown): [string | undefined, (event: FocusEvent) => void] {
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

/** A form's one button where it has no Save beside a Cancel, as onboarding's Next. */
export function SubmitButton({ disabled, onClick, children }: { disabled?: boolean; onClick?: () => void; children: ReactNode }) {
  const held = useHeld();
  return (
    <button type={onClick ? "button" : "submit"} className="primary" disabled={disabled || held} onClick={onClick}>
      {children}
    </button>
  );
}
