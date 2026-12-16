// One way to ask before a destructive action, in the page (#494).
import { type KeyboardEvent, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { KEEP_LABEL } from "./words";

/**
 * Whether a confirm is open, and what it asks about. Put `opener` on the button that opens it:
 * backing out puts focus back there, since the confirm replaces it while open.
 */
export function useConfirm<T = true>() {
  const [asking, setAsking] = useState<T>();
  const opener = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  useLayoutEffect(() => {
    if (asking !== undefined || !refocus.current) return;
    refocus.current = false;
    opener.current?.focus();
  }, [asking]);
  return {
    asking,
    opener,
    ask: (about: T) => setAsking(about),
    back: () => {
      refocus.current = true;
      setAsking(undefined);
    },
    /** After the action: the opener may be gone, so focus is left where it is. */
    done: () => setAsking(undefined),
  };
}

/**
 * The open confirm: the question in `children`, any `other` choice, the destructive `action`, then Keep. Focus starts on
 * Keep; Escape keeps.
 * The one place a destructive button is drawn (`button.danger`).
 */
export function Confirm(props: {
  action: ReactNode;
  onConfirm: () => void;
  onBack: () => void;
  busy?: boolean;
  /** Offers only Keep: the action cannot be done as asked. */
  refused?: boolean;
  as?: "p" | "span" | "div";
  children?: ReactNode;
  other?: ReactNode;
}) {
  const { action, onConfirm, onBack, busy = false, refused = false, as: Tag = "p", children, other } = props;
  const safe = useRef<HTMLButtonElement>(null);
  useEffect(() => safe.current?.focus(), []);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || busy) return;
    event.stopPropagation();
    onBack();
  };
  return (
    <Tag className="confirm" role="alert" onKeyDown={onKeyDown}>
      {children}
      {children != null && " "}
      <span className="confirm-choices">
        {other}
        {other != null && " "}
        <button type="button" className="danger" disabled={busy || refused} onClick={onConfirm}>
          {action}
        </button>{" "}
        <button ref={safe} type="button" disabled={busy} onClick={onBack}>
          {KEEP_LABEL}
        </button>
      </span>
    </Tag>
  );
}
