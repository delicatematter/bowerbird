// The one way to connect and test a thing at an address (docs/components.md, Buttons).
import { useEffect, useRef, useState, type ReactNode } from "react";
import { AskedMark, AskingButton, type Asked } from "./button";
import { withCode } from "./common";
import { useHeld } from "./form-hold";
import { capitalized, CONNECTED_LABEL, shownError } from "./words";

/**
 * Connect: `connect` saves what is typed for this one thing, then tests it. A spinner covers the word meanwhile; then a
 * check stands in its row, or a cross with the reason as text. It is the only place the state shows.
 */
export function ConnectButton(props: {
  /** What it connects, for a screen reader, where a page has more than one. */
  name?: string;
  disabled?: boolean;
  /** It saves the form around it, so what that form refuses holds it too (rule 60). */
  form?: boolean;
  /** Never rejects; undefined leaves no mark. */
  connect: () => Promise<Asked | undefined>;
  /** What the page itself knows. The newer of it and the last answer shows. */
  known?: Asked | "asking";
  /** The values in its fields: an edit takes the last answer away. */
  typed?: unknown;
  /** The other buttons of its row. */
  children?: ReactNode;
}) {
  const { name, known } = props;
  const held = useHeld();
  const [asking, setAsking] = useState(false);
  const [answer, setAnswer] = useState<Asked>();
  const now = useRef(false);
  const typed = JSON.stringify(props.typed);
  const seen = known === "asking" ? undefined : JSON.stringify(known);
  useEffect(() => {
    // The save of its own press empties the fields' draft.
    if (!now.current) setAnswer(undefined);
  }, [typed, seen]);
  const waits = asking || known === "asking";
  // While it asks, the last mark keeps its room, so a long reason moves nothing (rule 34).
  const last = useRef<Asked>(undefined);
  const mark = waits ? last.current : (answer ?? (known as Asked | undefined));
  useEffect(() => {
    last.current = mark;
  });
  const press = async () => {
    if (waits) return;
    now.current = true;
    setAsking(true);
    const heard = await props.connect().catch(() => undefined);
    setAnswer(heard);
    setAsking(false);
    now.current = false;
  };
  const why = mark && !mark.ok ? mark.reason : undefined;
  return (
    <div className="connect">
      <AskingButton label={name && `Connect ${name}`} waits={waits} disabled={props.disabled || (props.form && held)} onClick={() => void press()}>
        Connect
      </AskingButton>
      {props.children}
      {mark && <AskedMark asked={{ ok: mark.ok }} done={CONNECTED_LABEL} held={waits} />}
      {why && <span className={`connect-why tone-error${waits ? " held-room" : ""}`}>{typeof why === "string" ? withCode(capitalized(shownError(why))) : why}</span>}
    </div>
  );
}
