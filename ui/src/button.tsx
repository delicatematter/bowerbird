// Buttons by role (docs/components.md, Buttons). The page's one main action is primary; every other is secondary.
import { useState, type ReactNode, type Ref } from "react";
import { Spinner } from "./common";
import { Help } from "./help";
import { CheckIcon, CrossIcon } from "./icons";
import { TEST_FAILED, TEST_PASSED } from "./words";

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

/** Copy, then what came of it; both words hold the width, so nothing beside it moves (rule 34). */
export function ButtonCopy({ copied, disabled, onClick }: { copied?: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button type="button" className="primary saving-button" disabled={disabled} onClick={onClick}>
      <span className={copied && "off"}>Copy</span>
      <span className={copied ? undefined : "off"} role="status">
        {copied ?? "Copied"}
      </span>
    </button>
  );
}

/** What a Test or Check came to; `reason` is what its `?` says. */
export type Asked = { ok: true } | { ok: false; reason?: ReactNode };

/** The mark a finished Test, Check or save leaves beside its button. */
export function AskedMark({ asked, done = TEST_PASSED }: { asked: Asked; /** What a check means here. */ done?: string }) {
  const word = asked.ok ? done : TEST_FAILED;
  return (
    <span className="asked-mark" role="status">
      <span className={asked.ok ? "tone-success" : "tone-error"} role="img" aria-label={word}>
        {asked.ok ? <CheckIcon /> : <CrossIcon />}
      </span>
      {!asked.ok && <Help text={asked.reason} about={word} />}
    </span>
  );
}

/**
 * Any action but the page's main one. With `ask`, a spinner covers its word while the answer comes, at the button's
 * own size, and a mark stands before it once answered, so in a right-aligned row nothing beside it moves (rule 34).
 */
export function ButtonSecondary(props: Props & { /** Never rejects; undefined leaves no mark. */ ask?: () => Promise<Asked | undefined>; /** What the page itself knows of it, shown unasked and over the button's own answer. */ latest?: Asked | "asking"; /** Marked, not yet applied: drawn pressed in the pending tone. */ pending?: boolean }) {
  const [asking, setAsking] = useState(false);
  const [asked, setAsked] = useState<Asked>();
  const { ask } = props;
  const waits = asking || props.latest === "asking";
  const mark = props.latest === "asking" ? undefined : (props.latest ?? asked);
  const run = ask
    ? () => {
        if (waits) return;
        setAsking(true);
        void ask()
          .catch(() => undefined)
          .then((answer) => {
            setAsked(answer);
            setAsking(false);
          });
      }
    : props.onClick;
  // Busy, not disabled: a disabled button is drawn faded, which reads as unavailable.
  const drawn = (
    <button
      ref={props.ref}
      type="button"
      className={[ask && "asking-button", props.pending && "pending"].filter(Boolean).join(" ") || undefined}
      aria-label={props.label}
      aria-pressed={props.pending}
      aria-busy={waits || undefined}
      disabled={props.disabled}
      onClick={run}
    >
      {ask ? <span className="asking-word">{props.children}</span> : props.children}
      {waits && <Spinner />}
    </button>
  );
  if (!ask) return drawn;
  return (
    <span className="asked">
      {mark && !waits && <AskedMark asked={mark} />}
      {drawn}
    </span>
  );
}
