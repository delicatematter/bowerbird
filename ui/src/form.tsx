// The one dialog and the one form page: a list's Add and Edit open one of them, never a form on the list (#1218).
import { useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { useKeyColumn } from "./key-column";
import { Confirm } from "./confirm";
import { ErrorBox, Loading } from "./common";
import { PageHead } from "./page-head";
import { FormHold, useFormHold } from "./form-hold";
import { stopAt, useDraft } from "./fields";
import { Modal } from "./modal";
import { Link, navigate } from "./router";
import type { Saved, Submit } from "./notice";
import { SaveCancel, useSaving, type Saving } from "./save-cancel";

type FormProps = {
  /** What Save reads; Saved or Added follows once it worked. */
  submit: Submit;
  /** False keeps Save disabled: what a refused field does by itself (`FormHold`) needs no word here. */
  ready?: boolean;
  busy?: boolean;
  /** Beside Save and Cancel: what refused the whole save. */
  actions?: ReactNode;
  /** What it saved, for the Notice, or false when it did not. */
  onSubmit: () => Promise<Saved>;
  /** Asked before it is sent; false sends nothing. */
  before?: () => Promise<boolean>;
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

/** A field typed in after a save that worked is judged anew. */
const send = (submit: FormProps["onSubmit"], hold: ReturnType<typeof useFormHold>) => async () => {
  const saved = await submit();
  if (saved) hold.attempt(false);
  return saved;
};

function Buttons(props: FormProps & { saving: Saving; onCancel: () => void; className?: string }) {
  return (
    <SaveCancel className={props.className ?? "actions form-actions"} submit={props.submit} saving={props.saving} disabled={props.busy || props.ready === false} onCancel={props.onCancel}>
      {props.actions}
    </SaveCancel>
  );
}

/**
 * Over the page, in a `Modal`: Cancel, Escape, Back and a click beside it close it, asking first in place when `dirty`.
 * `head` replaces the plain heading. While `loading` it shows only a Loading line, so it opens once, whole (#2004).
 */
export function Dialog(
  props: FormProps & { label: string; head?: ReactNode; className?: string; dirty?: boolean; loading?: boolean; onClose: () => void },
) {
  const saving = useSaving(props.submit);
  const hold = useFormHold();
  // While asking: what had focus, to go back to on Keep.
  const [asking, setAsking] = useState<Element | null>();
  const close = () => {
    if (!props.dirty) props.onClose();
    else if (asking === undefined) setAsking(document.activeElement);
  };
  const keep = () => {
    setAsking(undefined);
    if (asking instanceof HTMLElement && asking.isConnected) asking.focus();
  };
  return (
    <Modal
      label={props.label}
      className={props.loading ? "dialog-waiting" : props.className}
      busy={props.loading}
      onClose={close}
      onKeyDown={enterSubmits}
      onSubmit={(event) => {
        event.preventDefault();
        hold.attempt(true);
        if (hold.held) setTimeout(stopAt); // Once React has drawn the refusals.
        else if (!props.busy && saving.now !== "running" && props.ready !== false) void saving.run(send(props.onSubmit, hold), props.before);
      }}
    >
      {props.loading ? (
        <Loading />
      ) : (
        <FormHold hold={hold}>
          {props.head ?? (
            <div className="dialog-head">
              <h2>{props.label}</h2>
            </div>
          )}
          <DialogScroll>{props.children}</DialogScroll>
          {asking === undefined ? (
            // The dialog's own className is not the buttons'.
            <Buttons {...props} saving={saving} className={undefined} onCancel={close} />
          ) : (
            <Confirm as="div" action="Close" onConfirm={props.onClose} onBack={keep}>
              Close without saving?
            </Confirm>
          )}
        </FormHold>
      )}
    </Modal>
  );
}

/** A dialog's fields, their key column as wide as its widest key, as a Settings page's is. */
function DialogScroll({ children }: { children: ReactNode }) {
  const scroll = useRef<HTMLDivElement>(null);
  useKeyColumn(scroll);
  return (
    <div className="dialog-scroll" ref={scroll}>
      {children}
    </div>
  );
}

type PageParts = { title: ReactNode; summary?: ReactNode; side?: ReactNode; back: { to: string; label: string }; top?: boolean; /** False: only the head's Save and Cancel, so a page draws one set. */ bottom?: boolean; after?: ReactNode };

/**
 * A thing with sections, on its own address: back to its list above the heading; Cancel and Escape go back there.
 * `top` puts Save and Cancel at the head's right end too. `after` is a tool that is not a field, under Save (ui.md).
 */
export function FormPage(props: FormProps & PageParts) {
  const cancel = () => navigate(props.back.to);
  const saving = useSaving(props.submit);
  const hold = useFormHold();
  return (
    <form
      className="form-page"
      noValidate
      onKeyDown={formKeys(cancel)}
      onSubmit={(event) => {
        event.preventDefault();
        hold.attempt(true);
        if (hold.held) setTimeout(stopAt); // Once React has drawn the refusals.
        else if (!props.busy && saving.now !== "running" && props.ready !== false) void saving.run(send(props.onSubmit, hold), props.before);
      }}
    >
      <FormHold hold={hold}>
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
                {props.top && <Buttons {...props} saving={saving} actions={undefined} className="page-head-save" onCancel={cancel} />}
              </>
            )
          }
        />
        {props.children}
        {props.bottom !== false && <Buttons {...props} saving={saving} onCancel={cancel} />}
        {props.after}
      </FormHold>
    </form>
  );
}

/** What refused a Draft's save as a whole. A refused field says so under its input, so no count repeats it (#1886). */
export function Refusals() {
  const draft = useDraft();
  return draft.failed ? <ErrorBox error={draft.failed} /> : null;
}

type DraftForm = Omit<FormProps, "busy" | "actions" | "before" | "onSubmit"> & { /** What the Notice names once saved. */ name: string };

/** A Dialog over a form `DraftProvider`: Save sends its Draft. */
export function DraftDialog(props: DraftForm & { label: string; head?: ReactNode; dirty?: boolean; loading?: boolean; onClose: () => void }) {
  const draft = useDraft();
  return (
    <Dialog
      {...props}
      dirty={props.dirty ?? draft.changes > 0}
      ready={props.ready !== false && draft.changes > 0}
      busy={draft.saving}
      actions={<Refusals />}
      before={draft.before}
      onSubmit={() => draft.save().then((worked) => worked && { name: props.name })}
    />
  );
}

/** A FormPage over a form `DraftProvider`; leaving it unsaved asks through the Draft's guard. */
export function DraftPage(props: DraftForm & PageParts) {
  const draft = useDraft();
  return (
    <FormPage
      {...props}
      ready={props.ready !== false && draft.changes > 0}
      busy={draft.saving}
      actions={<Refusals />}
      before={draft.before}
      onSubmit={() => draft.save().then((worked) => worked && { name: props.name })}
    />
  );
}
