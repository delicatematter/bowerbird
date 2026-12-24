// A row's place in an order the person sets, with the arrows that move it.
import { useEffect, useRef } from "react";

/** The last move; `n` makes each one new, so a second move the same way refocuses too. */
export type Moved = { by: -1 | 1; n: number };

export function MoveArrows(props: {
  /** Its place as shown: `1st`. Left out where the row shows it itself. */
  place?: string;
  /** What moves, for a screen reader: `Move <name> up`. */
  name: string;
  /** After "up" or "down" in that name. */
  within?: string;
  /** False: only its place. */
  movable?: boolean;
  /** Absent at that end. */
  up?: () => void;
  down?: () => void;
  /** This row's own last move, to keep focus on that arrow; `onFocused` once it has. */
  moved?: Moved;
  onFocused?: () => void;
}) {
  const { up, down, moved, within = "" } = props;
  const upButton = useRef<HTMLButtonElement>(null);
  const downButton = useRef<HTMLButtonElement>(null);
  const atTop = up === undefined;
  const atBottom = down === undefined;
  useEffect(() => {
    if (moved === undefined) return;
    // At the end it reached, that arrow is disabled: the other one takes focus.
    const toward = moved.by < 0 ? upButton.current : downButton.current;
    const other = moved.by < 0 ? downButton.current : upButton.current;
    (toward && !toward.disabled ? toward : other)?.focus();
    props.onFocused?.();
  }, [moved, atTop, atBottom]);
  return (
    <span className="move">
      {props.place !== undefined && <span className="position figure">{props.place}</span>}
      {props.movable !== false && (
        <span className="arrows">
          <button ref={upButton} type="button" className="link" aria-label={`Move ${props.name} up${within}`} title="Move up" disabled={atTop} onClick={up}>
            ↑
          </button>
          <button ref={downButton} type="button" className="link" aria-label={`Move ${props.name} down${within}`} title="Move down" disabled={atBottom} onClick={down}>
            ↓
          </button>
        </span>
      )}
    </span>
  );
}
