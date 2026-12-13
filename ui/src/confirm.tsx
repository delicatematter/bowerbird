// One way to ask before a destructive action, in the page (#494).
import { type KeyboardEvent, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";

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
 * The open confirm: `children` hold the question and the destructive button, then the safe choice
 * named `back`. Focus starts on the safe choice; Escape backs out.
 */
export function Confirm(props: {
  back: string;
  onBack: () => void;
  busy?: boolean;
  as?: "p" | "span" | "div";
  children: ReactNode;
}) {
  const { back, onBack, busy = false, as: Tag = "p", children } = props;
  const safe = useRef<HTMLButtonElement>(null);
  useEffect(() => safe.current?.focus(), []);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || busy) return;
    event.stopPropagation();
    onBack();
  };
  return (
    <Tag className="confirm" role="alert" onKeyDown={onKeyDown}>
      {children}{" "}
      <button ref={safe} type="button" disabled={busy} onClick={onBack}>
        {back}
      </button>
    </Tag>
  );
}
