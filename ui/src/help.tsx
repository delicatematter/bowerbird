// The one explanation: a question mark whose tooltip opens on hover, keyboard focus or a tap.
import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";

const GAP = 6;
const MARGIN = 8;
/** Long enough to cross the gap from the mark to the tip without it closing. */
const LINGER_MS = 120;
/** What a tip must not cover: the row of the thing it explains. */
const CLEAR = ".field, legend, th, tr, .panel-head";

/**
 * A question mark after the thing it explains, named "About `about`"; `text` shows above or below
 * that thing's row. With `id`, a field's input names the tip in `aria-describedby` too. No `text`, no mark.
 */
export function Help(props: { text?: ReactNode; about: string; id?: string }) {
  const own = useId();
  const tipId = props.id ?? own;
  const mark = useRef<HTMLButtonElement>(null);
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
      const at = mark.current;
      const box = tip.current;
      if (!at || !box) return;
      const spot = at.getBoundingClientRect();
      const row = (at.closest(CLEAR) ?? at).getBoundingClientRect();
      const { width, height } = box.getBoundingClientRect();
      const above = row.top - GAP - height;
      const below = row.bottom + GAP;
      const top = above >= MARGIN || below + height > window.innerHeight - MARGIN ? Math.max(MARGIN, above) : below;
      const left = Math.min(Math.max(MARGIN, spot.left - MARGIN), window.innerWidth - MARGIN - width);
      setStyle({ top, left: Math.max(MARGIN, left) });
    };
    place();
    window.addEventListener("scroll", place, true);
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("scroll", place, true);
      window.removeEventListener("resize", place);
    };
  }, [open]);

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
      if (!mark.current?.contains(target) && !tip.current?.contains(target)) setOpen(false);
    };
    document.addEventListener("keydown", escape, true);
    document.addEventListener("pointerdown", away);
    return () => {
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("pointerdown", away);
    };
  }, [open]);

  useEffect(() => () => window.clearTimeout(linger.current), []);

  if (props.text == null || props.text === "") return null;
  return (
    <>
      <button
        ref={mark}
        type="button"
        className="help-mark"
        aria-label={`About ${props.about}`}
        aria-describedby={tipId}
        onMouseEnter={show}
        onMouseLeave={hide}
        onFocus={show}
        onBlur={() => setOpen(false)}
        // Safari does not focus a tapped button, so the tap itself opens it.
        onClick={show}
      >
        ?
      </button>
      {createPortal(
        <span ref={tip} id={tipId} role="tooltip" className="tooltip" hidden={!open} style={style} onMouseEnter={show} onMouseLeave={hide}>
          {props.text}
        </span>,
        document.body,
      )}
    </>
  );
}
