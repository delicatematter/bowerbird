// The one shell over the page: every dialog and the leave question open in it (#1890).
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { InDialog, setBackCloses } from "./router";

const FOCUSABLE = ["a[href]", "button", "input:not([type='hidden'])", "select", "textarea", "[tabindex]:not([tabindex='-1'])"].join(", ");

const reachable = (box: HTMLElement) =>
  [...box.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
    // A hidden last stop would let Tab escape to the browser: #root is inert, so nothing behind catches it.
    (element) => !(element as HTMLButtonElement).disabled && element.getClientRects().length > 0,
  );

/** The dialogs open, the topmost last: it alone takes keys, and the page stays inert until all are gone. */
const open: symbol[] = [];

/** Enter in a form's field does not submit it: only its button does (rule 62). A field that acts on Enter does so itself. */
export function enterStays(event: KeyboardEvent<HTMLFormElement>) {
  if (event.key === "Enter" && event.target instanceof HTMLInputElement && event.target.form === event.currentTarget) event.preventDefault();
}

/**
 * Tab cycles inside it; Escape from anywhere, Back and a click beside it call `onClose`; focus comes back to what opened
 * it.
 */
export function Modal(props: {
  label: string;
  className?: string;
  /** Still reading what it shows. */
  busy?: boolean;
  onClose: () => void;
  onSubmit?: (event: FormEvent<HTMLFormElement>) => void;
  onKeyDown?: (event: KeyboardEvent<HTMLFormElement>) => void;
  children: ReactNode;
}) {
  const box = useRef<HTMLFormElement>(null);
  const close = useRef(props.onClose);
  close.current = props.onClose;
  // Read while rendering: by the effect, a field's autoFocus has taken it.
  const [opener] = useState(() => document.activeElement);
  useEffect(() => {
    const me = Symbol();
    open.push(me);
    const root = document.documentElement;
    const overflow = root.style.overflow;
    root.style.overflow = "hidden";
    // The page behind takes no focus and no pointer while it is open.
    const app = document.getElementById("root");
    app?.setAttribute("inert", "");
    if (!box.current?.contains(document.activeElement)) box.current?.focus();
    const back = setBackCloses(() => close.current());
    const keys = (event: globalThis.KeyboardEvent) => {
      const at = box.current;
      if (!at || event.defaultPrevented || open.at(-1) !== me) return;
      if (event.key === "Escape") {
        event.preventDefault();
        close.current();
        return;
      }
      if (event.key !== "Tab") return;
      const stops = reachable(at);
      if (stops.length === 0) return;
      const [first, last] = [stops[0], stops[stops.length - 1]];
      const active = document.activeElement;
      const inside = active instanceof HTMLElement && at.contains(active) && active !== at;
      const next = event.shiftKey ? (!inside || active === first ? last : null) : !inside || active === last ? first : null;
      if (!next) return;
      event.preventDefault();
      next.focus();
    };
    document.addEventListener("keydown", keys);
    return () => {
      document.removeEventListener("keydown", keys);
      setBackCloses(back);
      root.style.overflow = overflow;
      open.splice(open.indexOf(me), 1);
      if (open.length === 0) app?.removeAttribute("inert");
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, []);
  // In the body: inside the header's stacking context the backdrop could not cover the page.
  return createPortal(
    <div className="dialog-backdrop" onPointerDown={(event) => event.target === event.currentTarget && close.current()}>
      <form
        ref={box}
        tabIndex={-1}
        // Our refusals show beside the field; the browser's own would stop Save before them.
        noValidate
        className={`dialog${props.className ? ` ${props.className}` : ""}`}
        role="dialog"
        aria-modal="true"
        aria-label={props.label}
        aria-busy={props.busy || undefined}
        onSubmit={props.onSubmit ?? ((event) => event.preventDefault())}
        onKeyDown={(event) => {
          props.onKeyDown?.(event);
          enterStays(event);
        }}
      >
        <InDialog.Provider value={true}>{props.children}</InDialog.Provider>
      </form>
    </div>,
    document.body,
  );
}

