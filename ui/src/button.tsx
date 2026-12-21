// Buttons by role (docs/components.md, Buttons). The page's one main action is primary; every other is secondary.
import { useState, type ReactNode, type Ref } from "react";
import { Spinner } from "./common";

type Props = {
  children: ReactNode;
  /** The accessible name, where the words alone do not say what it acts on (`Add user`). */
  label?: string;
  disabled?: boolean;
  ref?: Ref<HTMLButtonElement>;
  onClick?: () => void;
};

const button = (className: string | undefined) =>
  function Button(props: Props) {
    return (
      <button ref={props.ref} type="button" className={className} aria-label={props.label} disabled={props.disabled} onClick={props.onClick}>
        {props.children}
      </button>
    );
  };

export const ButtonPrimary = button("primary");
export const ButtonDanger = button("danger");
export const ButtonLink = button("link");

/**
 * Any action but the page's main one. With `ask`, a spinner covers its word while the answer comes, at the button's
 * own size, so nothing beside it moves (rule 34); the answer is the row's state word, which each caller shows.
 */
export function ButtonSecondary(props: Props & { /** Never rejects. */ ask?: () => Promise<unknown>; /** Marked, not yet applied: drawn pressed in the pending tone. */ pending?: boolean }) {
  const [asking, setAsking] = useState(false);
  const { ask } = props;
  const run = ask
    ? () => {
        if (asking) return;
        setAsking(true);
        void ask()
          .catch(() => undefined)
          .finally(() => setAsking(false));
      }
    : props.onClick;
  // Busy, not disabled: a disabled button is drawn faded, which reads as unavailable.
  return (
    <button
      ref={props.ref}
      type="button"
      className={[ask && "asking-button", props.pending && "pending"].filter(Boolean).join(" ") || undefined}
      aria-label={props.label}
      aria-pressed={props.pending}
      aria-busy={asking || undefined}
      disabled={props.disabled}
      onClick={run}
    >
      {ask ? <span className="asking-word">{props.children}</span> : props.children}
      {asking && <Spinner />}
    </button>
  );
}
