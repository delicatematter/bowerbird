// The one tooltip: text beside a control on hover, keyboard focus or a tap; Escape hides it.
import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";

const GAP = 6;
const MARGIN = 8;
/** Long enough to cross the gap from the control to the tip without it closing. */
const LINGER_MS = 120;

/**
 * Shows `text` next to `children`, above or below the nearest `clear` ancestor (a form row) so it
 * never covers the field it is about, and inside the window. With `id`, the tip is that element
 * and a field names it in `aria-describedby`; without, the control already says it. `focusable`
 * makes an anchor that is no control (a pill, a time) take focus, described by its tip, where the
 * tip is the only place a fact shows; never combined with `id`. No `text`, no tip.
 */
export function Tooltip(props: { text?: ReactNode; id?: string; clear?: string; focusable?: boolean; children: ReactNode }) {
  const own = useId();
  const tipId = props.id ?? (props.focusable ? own : undefined);
  const anchor = useRef<HTMLSpanElement>(null);
  const tip = useRef<HTMLSpanElement>(null);
  const linger = useRef<number | undefined>(undefined);
  const [open, setOpen] = useState(false);
  const [style, setStyle] = useState<CSSProperties>({ visibility: "hidden" });

  const show = () => {
    window.clearTimeout(linger.current);
    setOpen(true);
  };
  const hide = () => {
    window.clearTimeout(linger.current);
    linger.current = window.setTimeout(() => setOpen(false), LINGER_MS);
  };

  useLayoutEffect(() => {
    if (!open) {
      setStyle({ visibility: "hidden" });
      return;
    }
    const place = () => {
      const control = anchor.current;
      const box = tip.current;
      if (!control || !box) return;
      const at = control.getBoundingClientRect();
      const row = ((props.clear && control.closest(props.clear)) || control).getBoundingClientRect();
      const { width, height } = box.getBoundingClientRect();
      const above = row.top - GAP - height;
      const below = row.bottom + GAP;
      const top = above >= MARGIN || below + height > window.innerHeight - MARGIN ? Math.max(MARGIN, above) : below;
      const left = Math.min(Math.max(MARGIN, at.left - MARGIN), window.innerWidth - MARGIN - width);
      setStyle({ top, left: Math.max(MARGIN, left) });
    };
    place();
    window.addEventListener("scroll", place, true);
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("scroll", place, true);
      window.removeEventListener("resize", place);
    };
  }, [open, props.clear]);

  useEffect(() => {
    if (!open) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // One Escape closes the tip alone, not a dialog or leave guard under it.
      event.stopPropagation();
      setOpen(false);
    };
    const away = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!anchor.current?.contains(target) && !tip.current?.contains(target)) setOpen(false);
    };
    document.addEventListener("keydown", escape, true);
    document.addEventListener("pointerdown", away);
    return () => {
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("pointerdown", away);
    };
  }, [open]);

  useEffect(() => () => window.clearTimeout(linger.current), []);

  return (
    <span
      ref={anchor}
      className="tip-anchor"
      tabIndex={props.focusable ? 0 : undefined}
      aria-describedby={props.focusable ? tipId : undefined}
      onMouseEnter={show}
      onMouseLeave={hide}
      onFocus={show}
      onBlur={() => setOpen(false)}
      // A tap opens it; Safari does not focus a tapped button, so a tap elsewhere closes it.
      onClick={show}
    >
      {props.children}
      {createPortal(
        <span
          ref={tip}
          id={tipId}
          role="tooltip"
          aria-hidden={tipId ? undefined : true}
          className="tooltip"
          hidden={!open || !props.text}
          style={style}
          onMouseEnter={show}
          onMouseLeave={hide}
        >
          {props.text}
        </span>,
        document.body,
      )}
    </span>
  );
}
