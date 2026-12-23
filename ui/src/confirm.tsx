// One way to ask before a destructive action, in the page (#494).
import { type KeyboardEvent, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ButtonDanger } from "./button";
import { KEEP_LABEL } from "./words";

/** Closes the one confirm open: opening another closes it (#2448). */
let closeOpen: (() => void) | undefined;

/**
 * Whether a confirm is open, and what it asks about. Put `opener` on the button that opens it:
 * backing out puts focus back there, since the confirm replaces it while open.
 */
export function useConfirm<T = true>() {
  const [asking, setAsking] = useState<T>();
  const opener = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  const close = useRef(() => setAsking(undefined)).current;
  const closed = () => {
    if (closeOpen === close) closeOpen = undefined;
  };
  useEffect(() => closed, []);
  useLayoutEffect(() => {
    if (asking !== undefined || !refocus.current) return;
    refocus.current = false;
    opener.current?.focus();
  }, [asking]);
  return {
    asking,
    opener,
    ask: (about: T) => {
      if (closeOpen !== close) closeOpen?.();
      closeOpen = close;
      setAsking(about);
    },
    back: () => {
      closed();
      refocus.current = true;
      setAsking(undefined);
    },
    /** After the action: the opener may be gone, so focus is left where it is. */
    done: () => {
      closed();
      setAsking(undefined);
    },
  };
}

/**
 * The open confirm: the question in `children`, any `other` choice, the destructive `action`, then Keep (`back`). Focus starts on
 * it; Escape keeps.
 * The one place a destructive button is drawn (`button.danger`).
 */
export function Confirm(props: {
  /** Absent when it cannot be done: only Keep shows (#2448). */
  action?: ReactNode;
  onConfirm: () => void;
  onBack: () => void;
  busy?: boolean;
  /** The action shows disabled: it becomes possible once the confirm's own choice is made. */
  refused?: boolean;
  /** The way out's word, Cancel in a dialog; Keep without it. */
  back?: string;
  as?: "p" | "span" | "div";
  children?: ReactNode;
  other?: ReactNode;
}) {
  const { action, onConfirm, onBack, busy = false, refused = false, back = KEEP_LABEL, as: Tag = "p", children, other } = props;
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
        {action != null && (
          <>
            <ButtonDanger disabled={busy || refused} onClick={onConfirm}>{action}</ButtonDanger>{" "}
          </>
        )}
        <button ref={safe} type="button" disabled={busy} onClick={onBack}>
          {back}
        </button>
      </span>
    </Tag>
  );
}
