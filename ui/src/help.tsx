// The one explanation: a question mark whose tooltip opens on hover, keyboard focus or a tap.
import { createContext, useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { withCode } from "./common";
import { HINTS } from "./hints";

const GAP = 6;
const MARGIN = 8;
/** What a tip must not cover: the row of the thing it explains. */
const CLEAR = ".field, legend, th, tr, .panel-head";

/** The row a tip keeps clear: a field, header or table row around the mark, else the first box that is not inline. */
export function rowOf(mark: Element): Element {
  const known = mark.closest(CLEAR);
  if (known) return known;
  let at = mark.parentElement;
  while (at && at !== document.body && /^(inline|contents)/.test(getComputedStyle(at).display)) at = at.parentElement;
  return at ?? document.body;
}

/** The id prefix of the keys a form draws, for their hints: `tracker.` on a Tracker's form; Settings has none. */
export const HintScope = createContext("");

/** The hint `tip` names in hints.ts, each `{name}` in it filled from `fill`; undefined when it has none. */
export function tipText(tip: string | undefined, fill: Record<string, string> = {}): ReactNode | undefined {
  if (tip === undefined || !Object.hasOwn(HINTS, tip)) return undefined;
  return withCode(HINTS[tip].replace(/\{(\w+)\}/g, (whole, name: string) => fill[name] ?? whole));
}

/** Text that draws nothing, as `withCode("")`'s `[""]`: a mark over it would open an empty tip. */
function blank(text: ReactNode): boolean {
  if (Array.isArray(text)) return text.every(blank);
  return text == null || typeof text === "boolean" || (typeof text === "string" && text.trim() === "");
}

/**
 * A question mark after the thing it explains, named "About `about`"; its tip shows above or below
 * that thing's row. `tip` names the hint in hints.ts; `text` is a fact the page holds instead (an error, a reason the
 * server gave, a file's headers), never a hint written here (hints.test.ts). With `details` it is named
 * "Details of `about`", for facts the row has no room for. With `head`, that value is the mark, as a
 * Level's size for a file, read out as `label` where its own text does not say enough; with `off` too, it is a button that cannot act, and the tip says why. With `id`, a field's input names the tip in `aria-describedby` too. Nothing to show, no mark.
 * The tip takes no pointer (style.css), so a control under it stays in reach, and it closes as the pointer leaves the mark.
 */
export function Help(props: { tip?: string; fill?: Record<string, string>; text?: ReactNode; about: string; id?: string; details?: boolean; head?: ReactNode; label?: string; off?: boolean }) {
  const own = useId();
  const tipId = props.id ?? own;
  const mark = useRef<HTMLButtonElement>(null);
  const tip = useRef<HTMLSpanElement>(null);
  const [open, setOpen] = useState(false);
  const [style, setStyle] = useState<CSSProperties>({ visibility: "hidden" });

  const show = () => setOpen(true);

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
      const row = rowOf(at).getBoundingClientRect();
      const { width, height } = box.getBoundingClientRect();
      const above = row.top - GAP - height;
      const below = row.bottom + GAP;
      const top = above >= MARGIN || below + height > window.innerHeight - MARGIN ? Math.max(MARGIN, above) : below;
      // Inside the page column, as every box is (rule 55); the window's edge where there is no column.
      const main = document.querySelector("main");
      const frame = main?.getBoundingClientRect();
      const pad = main ? getComputedStyle(main) : undefined;
      const start = Math.max(MARGIN, frame && pad ? frame.left + parseFloat(pad.paddingLeft) : 0);
      const end = Math.min(window.innerWidth - MARGIN, frame && pad ? frame.right - parseFloat(pad.paddingRight) : Infinity);
      const left = Math.min(Math.max(start, spot.left - MARGIN), end - width);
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
      if (!mark.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("keydown", escape, true);
    document.addEventListener("pointerdown", away);
    return () => {
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("pointerdown", away);
    };
  }, [open]);

  const text = props.tip === undefined ? props.text : tipText(props.tip, props.fill);
  if (blank(text)) return null;
  return (
    <>
      <button
        ref={mark}
        type="button"
        className={props.head === undefined ? "help-mark" : props.off ? undefined : "tip-value"}
        aria-disabled={props.off || undefined}
        aria-label={props.head === undefined ? `${props.details ? "Details of" : "About"} ${props.about}` : props.label}
        aria-describedby={tipId}
        onMouseEnter={show}
        onMouseLeave={() => setOpen(false)}
        onFocus={show}
        onBlur={() => setOpen(false)}
        // Safari does not focus a tapped button, so the tap itself opens it.
        onClick={show}
      >
        {props.head ?? "?"}
      </button>
      {createPortal(
        <span ref={tip} id={tipId} role="tooltip" className="tooltip" hidden={!open} style={style}>
          {text}
        </span>,
        document.body,
      )}
    </>
  );
}
