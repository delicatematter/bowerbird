// The one dialog and the one form page: a list's Add and Edit open one of them, never a form on the list (#1218).
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ErrorBox } from "./common";
import { PageHead } from "./page-head";
import { useDraft } from "./fields";
import { Link, navigate } from "./router";
import { sayDone, type Saved, type Submit } from "./notice";
import { SaveCancel } from "./save-cancel";

type FormProps = {
  /** What Save reads; Saved or Added follows once it worked. */
  submit: Submit;
  /** False keeps Save disabled. */
  ready?: boolean;
  busy?: boolean;
  /** Beside Save and Cancel: what refused the whole save. */
  actions?: ReactNode;
  /** What it saved, for the Notice, or false when it did not. */
  onSubmit: () => Promise<Saved>;
  children: ReactNode;
};

/** Enter in a field submits, as in a form whose focus may be on the form itself; a field that took it first keeps it. */
function enterSubmits(event: KeyboardEvent<HTMLFormElement>) {
  const target = event.target as HTMLElement;
  if (event.key !== "Enter" || event.defaultPrevented || event.nativeEvent.isComposing) return;
  if (target.closest("button, select, textarea, a")) return;
  event.preventDefault();
  event.currentTarget.requestSubmit();
}

/** Escape cancels; Enter submits. */
const formKeys = (cancel: () => void) => (event: KeyboardEvent<HTMLFormElement>) => {
  if (event.key === "Escape" && !event.defaultPrevented) {
    event.preventDefault();
    event.stopPropagation();
    cancel();
    return;
  }
  enterSubmits(event);
};

function Buttons(props: FormProps & { onCancel: () => void; className?: string }) {
  return (
    <SaveCancel className={props.className ?? "actions form-actions"} submit={props.submit} disabled={props.busy || props.ready === false} onCancel={props.onCancel}>
      {props.actions}
    </SaveCancel>
  );
}

/**
 * Over the page: Cancel, Escape and a click beside it close it, asking first when `dirty`; focus
 * comes back to what opened it. `head` replaces the plain heading.
 */
export function Dialog(props: FormProps & { label: string; head?: ReactNode; className?: string; dirty?: boolean; onClose: () => void }) {
  const form = useRef<HTMLFormElement>(null);
  // Read while rendering: by the effect, a field's autoFocus has taken it.
  const [opener] = useState(() => document.activeElement);
  useEffect(() => {
    const root = document.documentElement;
    const overflow = root.style.overflow;
    root.style.overflow = "hidden";
    // The page behind takes no focus while it is open.
    const app = document.getElementById("root");
    app?.setAttribute("inert", "");
    if (!form.current?.contains(document.activeElement)) form.current?.focus();
    return () => {
      root.style.overflow = overflow;
      app?.removeAttribute("inert");
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, []);
  const close = () => {
    if (!props.dirty || window.confirm("Close without saving?")) props.onClose();
  };
  // In the body: inside the header's stacking context the backdrop could not cover the page.
  return createPortal(
    <div className="dialog-backdrop" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <form
        ref={form}
        tabIndex={-1}
        // Our refusals show beside the field; the browser's own would stop Save before them.
        noValidate
        className={`dialog${props.className ? ` ${props.className}` : ""}`}
        role="dialog"
        aria-modal="true"
        aria-label={props.label}
        onKeyDown={formKeys(close)}
        onSubmit={(event) => {
          event.preventDefault();
          if (!props.busy && props.ready !== false) void sayDone(props.submit, props.onSubmit());
        }}
      >
        {props.head ?? (
          <div className="dialog-head">
            <h2>{props.label}</h2>
          </div>
        )}
        <div className="dialog-scroll">{props.children}</div>
        {/* The dialog's own className is not the buttons'. */}
        <Buttons {...props} className={undefined} onCancel={close} />
      </form>
    </div>,
    document.body,
  );
}

/**
 * A thing with sections, on its own address: back to its list above the heading; Cancel and Escape go back there.
 * `top` puts Save and Cancel at the head's right end too.
 */
export function FormPage(props: FormProps & { title: ReactNode; summary?: ReactNode; side?: ReactNode; back: { to: string; label: string }; top?: boolean }) {
  const cancel = () => navigate(props.back.to);
  return (
    <form
      className="form-page"
      noValidate
      onKeyDown={formKeys(cancel)}
      onSubmit={(event) => {
        event.preventDefault();
        if (!props.busy && props.ready !== false) void sayDone(props.submit, props.onSubmit());
      }}
    >
      <p className="form-page-back">
        <Link to={props.back.to}>← {props.back.label}</Link>
      </p>
      <PageHead
        title={props.title}
        summary={props.summary}
        actions={
          (props.side || props.top) && (
            <>
              {props.side}
              {props.top && <Buttons {...props} actions={undefined} className="page-head-save" onCancel={cancel} />}
            </>
          )
        }
      />
      {props.children}
      <Buttons {...props} onCancel={cancel} />
    </form>
  );
}

/** What refused a Draft's save as a whole, and how many fields it refused. */
export function Refusals() {
  const draft = useDraft();
  return (
    <>
      {draft.errors.length > 0 && <span className="trouble">{draft.errors.length} not saved</span>}
      {draft.failed && <ErrorBox error={draft.failed} />}
    </>
  );
}

type DraftForm = Omit<FormProps, "busy" | "actions" | "onSubmit"> & { /** What the Notice names once saved. */ name: string };

/** A Dialog over a form `DraftProvider`: Save sends its Draft. */
export function DraftDialog(props: DraftForm & { label: string; dirty?: boolean; onClose: () => void }) {
  const draft = useDraft();
  return (
    <Dialog
      {...props}
      dirty={props.dirty ?? draft.changes > 0}
      ready={props.ready !== false && draft.changes > 0}
      busy={draft.saving}
      actions={<Refusals />}
      onSubmit={() => draft.save().then((worked) => worked && { name: props.name })}
    />
  );
}

/** A FormPage over a form `DraftProvider`; leaving it unsaved asks through the Draft's guard. */
export function DraftPage(props: DraftForm & { title: ReactNode; summary?: ReactNode; side?: ReactNode; back: { to: string; label: string }; top?: boolean }) {
  const draft = useDraft();
  return (
    <FormPage
      {...props}
      ready={props.ready !== false && draft.changes > 0}
      busy={draft.saving}
      actions={<Refusals />}
      onSubmit={() => draft.save().then((worked) => worked && { name: props.name })}
    />
  );
}

/** The one way into a list's form. It reads Add, as the heading names `thing`; `label` where the heading does not. */
export function AddButton(props: { thing: string; label?: string; onClick: () => void }) {
  return (
    <button type="button" className="primary add-button" aria-label={`Add ${props.thing}`} onClick={props.onClick}>
      {props.label ?? "Add"}
    </button>
  );
}
