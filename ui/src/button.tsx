// Buttons by role (docs/components.md, Buttons). The page's one main action is primary; every other is secondary.
import { useState, type ReactNode, type Ref } from "react";
import { Spinner, whyWords } from "./common";
import { useConfirm, type Confirm } from "./confirm";
import { Help } from "./help";
import type { Off } from "./want-actions";
import { AttentionIcon, CheckIcon, CrossIcon } from "./icons";
import { CHECKING_LABEL, ATTENTION_LABEL, TEST_FAILED, TEST_PASSED } from "./words";

type Props = {
  children: ReactNode;
  /** The accessible name, where the words alone do not say what it acts on (`Add user`). */
  label?: string;
  /** What its press does, where the word alone does not say it. */
  title?: string;
  disabled?: boolean;
  ref?: Ref<HTMLButtonElement>;
  /** Asked first, in a dialog with these words: `onClick` runs once it is confirmed. */
  confirm?: Confirm;
  /** With `confirm`, a promise keeps the dialog open until it ends, and a throw shows in it. */
  onClick?: () => unknown;
};

const button = (className: string | undefined) =>
  function Button(props: Props) {
    const { press, dialog } = useConfirm(props.confirm, props.onClick);
    return (
      <>
        <button ref={props.ref} type="button" className={className} aria-label={props.label} title={props.title} disabled={props.disabled} onClick={press}>
          {props.children}
        </button>
        {dialog}
      </>
    );
  };

export const ButtonPrimary = button("primary");
export const ButtonDanger = button("danger");
export const ButtonLink = button("link");

/** Copy, then what came of it; both words hold the width, so nothing beside it moves (rule 34). `one`: of several, so none is the primary. */
export function ButtonCopy({ copied, disabled, one, label, onClick }: { copied?: string; disabled?: boolean; one?: boolean; label?: string; onClick: () => void }) {
  return (
    <button type="button" className={one ? "saving-button" : "primary saving-button"} disabled={disabled} aria-label={label && !copied ? `Copy ${label}` : undefined} onClick={onClick}>
      <span className={copied && "off"}>Copy</span>
      <span className={copied ? undefined : "off"} role="status">
        {copied ?? "Copied"}
      </span>
    </button>
  );
}

/** What a Check or Connect came to. `attention`: it passed, and this is worth knowing. */
export type Asked = { ok: true; attention?: ReactNode } | { ok: false; reason?: ReactNode };

/** The mark a finished Check, Connect or save leaves beside its button; a failed one's reason stands after it in words (rule 25). */
export function AskedMark({ asked, done = TEST_PASSED, held = false }: { asked: Asked; /** What a check means here. */ done?: string; /** Only its room. */ held?: boolean }) {
  const [word, tone, Icon, why] = !asked.ok
    ? [TEST_FAILED, "tone-error", CrossIcon, asked.reason]
    : asked.attention
      ? [ATTENTION_LABEL, "tone-attention", AttentionIcon, asked.attention]
      : [done, "tone-success", CheckIcon, undefined];
  return (
    <span className={`asked-mark${held ? " held-room" : ""}`} role="status">
      <span className={tone} role="img" aria-label={word}>
        <Icon />
      </span>
      {asked.ok ? <Help text={why} about={word} /> : why && <span className="asked-why tone-error">{whyWords(why)}</span>}
    </span>
  );
}

/** The mark of a checked field, after its button: the spinner while the check runs, then a check, an attention mark with its tip, or a cross, whose reason the field says under it (rule 76). It keeps its room, so nothing before it moves. */
export function CheckedMark({ asked }: { asked: Asked | "asking" | undefined }) {
  return <span className="checked-mark">{asked === "asking" ? <Spinner label={CHECKING_LABEL} /> : asked && <AskedMark asked={asked.ok ? asked : { ok: false }} />}</span>;
}

/** A button that asks: a spinner covers its word while the answer comes, at the button's own size. */
export function AskingButton(props: Omit<Props, "confirm"> & { waits: boolean }) {
  // Busy, not disabled: a disabled button is drawn faded, which reads as unavailable.
  return (
    <button
      ref={props.ref}
      type="button"
      className="asking-button"
      aria-label={props.label}
      title={props.title}
      aria-busy={props.waits || undefined}
      disabled={props.disabled}
      onClick={props.onClick}
    >
      <span className="asking-word">{props.children}</span>
      {props.waits && <Spinner />}
    </button>
  );
}

/**
 * Any action but the page's main one. With `ask`, a spinner covers its word while the answer comes, and a mark stands
 * before it once answered, so in a right-aligned row nothing beside it moves (rule 34).
 */
export function ButtonSecondary(props: Props & { /** Never rejects; undefined leaves no mark. */ ask?: () => Promise<Asked | undefined>; /** Marked, not yet applied: drawn pressed in the pending tone. */ pending?: boolean; /** It cannot act: it stays, faded, and its tooltip says why. */ off?: Off }) {
  const [asking, setAsking] = useState(false);
  const [asked, setAsked] = useState<Asked>();
  const { ask } = props;
  const { press, dialog } = useConfirm(props.confirm, props.onClick);
  if (props.off) return <Help {...props.off} about="" head={props.children} label={props.label} off />;
  if (!ask) {
    return (
      <>
        <button ref={props.ref} type="button" className={props.pending ? "pending" : undefined} aria-label={props.label} title={props.title} aria-pressed={props.pending} disabled={props.disabled} onClick={press}>
          {props.children}
        </button>
        {dialog}
      </>
    );
  }
  const run = () => {
    if (asking) return;
    setAsking(true);
    void ask()
      .catch(() => undefined)
      .then((answer) => {
        setAsked(answer);
        setAsking(false);
      });
  };
  return (
    <span className="asked">
      {asked && !asking && <AskedMark asked={asked} />}
      <AskingButton ref={props.ref} label={props.label} title={props.title} waits={asking} disabled={props.disabled} onClick={run}>
        {props.children}
      </AskingButton>
    </span>
  );
}

/** Both words hold the width, so a switch moves no button beside it (rule 34). */
export function SwitchWord({ shown, other }: { shown: string; other: string }) {
  return (
    <span className="saving-button">
      <span>{shown}</span>
      <span className="off">{other}</span>
    </span>
  );
}
