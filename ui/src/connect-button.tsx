// The one way to connect and test a thing at an address (docs/components.md, Buttons).
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { AskedMark, AskingButton, ButtonSecondary, type Asked } from "./button";
import { Spinner, toOperationError, whyWords } from "./common";
import { useHeld, useStepAsk } from "./form-hold";
import type { Off } from "./want-actions";
import { CHECKING_LABEL, CONNECTED_LABEL } from "./words";

/**
 * Connect: `connect` tests the thing with the values in view, saved or not, and saves nothing. A spinner covers the word
 * meanwhile; then a check stands in its row, or a cross with the reason as text. It is the only place the state shows.
 */
export function ConnectButton(props: {
  /** What it connects, for a screen reader, where a page has more than one. */
  name?: string;
  disabled?: boolean;
  /** It cannot connect: its tooltip says why (rule 30). */
  off?: Off;
  /** It sends the form around it, so what that form refuses holds it too (rule 60). */
  form?: boolean;
  /** What it throws is the reason of its cross; undefined leaves no mark. */
  connect: () => Promise<Asked | undefined>;
  /** What the page itself knows. The newer of it and the last answer shows. */
  known?: Asked | "asking";
  /** The values typed in its fields, undefined with none: an edit takes the last answer away. */
  typed?: unknown;
  /** Those values are being saved: the answer they had stands for the saved ones too. */
  saving?: boolean;
  /** Presses itself, once. */
  itself?: boolean;
  /** Told each mark it shows; undefined while it asks. */
  onMark?: (mark: Asked | undefined) => void;
  /** The other buttons of its row. */
  children?: ReactNode;
}) {
  const { name, known } = props;
  const held = useHeld();
  const [asking, setAsking] = useState(false);
  const [answer, setAnswer] = useState<Asked>();
  const now = useRef(false);
  const typed = JSON.stringify(props.typed);
  const inView = useRef(typed);
  inView.current = typed;
  const seen = known === "asking" ? undefined : JSON.stringify(known);
  const wasSaving = useRef(false);
  useEffect(() => {
    // While its own press runs, `known` moves with it.
    if (!now.current && !(wasSaving.current && typed === undefined)) setAnswer(undefined);
  }, [typed, seen]);
  useEffect(() => {
    wasSaving.current = !!props.saving;
  }, [props.saving]);
  const waits = asking || known === "asking";
  useStepAsk(waits);
  // While it asks, the last mark keeps its room, so a long reason moves nothing (rule 34).
  const last = useRef<Asked>(undefined);
  const mark = waits ? last.current : (answer ?? (known as Asked | undefined));
  useEffect(() => {
    last.current = mark;
  });
  const { onMark } = props;
  const shown = waits ? undefined : mark;
  useLayoutEffect(() => onMark?.(shown), [shown?.ok]);
  const press = async () => {
    if (waits) return;
    now.current = true;
    setAsking(true);
    const heard = await props.connect().catch((error: unknown): Asked => ({ ok: false, reason: toOperationError(error).message }));
    // Edited meanwhile, the answer is for other values.
    setAnswer(inView.current === typed ? heard : undefined);
    setAsking(false);
    now.current = false;
  };
  const pressed = useRef(false);
  useEffect(() => {
    if (!props.itself || pressed.current) return;
    pressed.current = true;
    void press();
  }, [props.itself]);
  return (
    <div className="connect">
      {props.off ? (
        <ButtonSecondary label={name && `Connect ${name}`} off={props.off} onClick={() => undefined}>
          Connect
        </ButtonSecondary>
      ) : (
        <AskingButton label={name && `Connect ${name}`} waits={waits} disabled={props.disabled || (props.form && held)} onClick={() => void press()}>
          Connect
        </AskingButton>
      )}
      {props.children}
      <Answer mark={mark} held={waits} />
    </div>
  );
}

/** The check, or the cross and its reason as text. */
function Answer({ mark, held }: { mark?: Asked; /** Only its room. */ held?: boolean }) {
  const why = mark && !mark.ok ? mark.reason : undefined;
  return (
    <>
      {mark && <AskedMark asked={{ ok: mark.ok }} done={CONNECTED_LABEL} held={held} />}
      {why && <span className={`connect-why tone-error${held ? " held-room" : ""}`}>{whyWords(why)}</span>}
    </>
  );
}

/** What one Connect over several things came to for one of them, in that thing's own place: a spinner, then its answer. */
export function ConnectAnswer({ asked }: { asked: Asked | "asking" | undefined }) {
  if (asked === undefined) return null;
  return <div className="connect">{asked === "asking" ? <Spinner label={CHECKING_LABEL} /> : <Answer mark={asked} />}</div>;
}
